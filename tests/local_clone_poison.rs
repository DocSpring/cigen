//! `local_clone:` against a mirror whose objects lie: a hostile step running as the mirror's
//! owner rewrites an object file in place. Git doesn't re-hash objects it reads, so the checkout
//! and `git status` can't see it; Verify's re-hash must fail the job.

mod support;
#[path = "local_clone/world.rs"]
mod world;

use std::path::Path;

use world::{FILES, World, git};

/// Writes `object`'s file in the mirror as a loose object of `kind` holding `body`, under the
/// old name: what a hostile step running as the mirror's owner could do. The packs move out
/// first, unpacked, so the loose file is the only copy. git writes the lying object in a scratch
/// repository, under its true name, and the file is copied over.
fn poison(world: &World, object: &str, kind: &str, body: &[u8]) {
    let mirror = world.mirror();
    let packs = mirror.join("objects/pack");
    let moved = world.root.join("packs");
    std::fs::create_dir_all(&moved).unwrap();
    for entry in std::fs::read_dir(&packs).unwrap() {
        let path = entry.unwrap().path();
        let to = moved.join(path.file_name().unwrap());
        std::fs::rename(&path, &to).unwrap();
        if to.extension().is_some_and(|e| e == "pack") {
            let pack = std::fs::File::open(&to).unwrap();
            let output = cigen::git::command(&mirror)
                .args(["unpack-objects", "-q"])
                .current_dir(&mirror)
                .stdin(pack)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
    }
    let scratch = world.root.join("scratch");
    if !scratch.exists() {
        std::fs::create_dir_all(&scratch).unwrap();
        git(&scratch, &["init", "-q", "--bare"]);
    }
    let body_file = world.root.join("body");
    std::fs::write(&body_file, body).unwrap();
    let written = git(
        &scratch,
        &[
            "hash-object",
            "-t",
            kind,
            "-w",
            &body_file.to_string_lossy(),
        ],
    );
    let loose = |dir: &Path, id: &str| dir.join(format!("objects/{}/{}", &id[..2], &id[2..]));
    let lie = std::fs::read(loose(&scratch, &written)).unwrap();
    let file = loose(&mirror, object);
    let mut permissions = std::fs::metadata(&file).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&file, permissions).unwrap();
    std::fs::write(&file, lie).unwrap();
}

/// A fresh workspace's job after the mirror was poisoned, with `fetch-depth: 0`, which fetches
/// nothing the mirror has (a depth-1 fetch can bring the server's honest copy of an object, which
/// the workspace then reads before the mirror's): Prepare and the checkout succeed, and Verify
/// must fail.
fn poisoned_job_fails(world: &World, sha: &str, says: &[&str]) {
    std::fs::remove_dir_all(world.workspace()).unwrap();
    std::fs::create_dir_all(world.workspace()).unwrap();
    let said = world.prepare(sha, &[]);
    world.checkout_at(sha, false);
    assert!(world.borrows(), "the checkout dropped the mirror: {said}");
    // git status re-reads a file written in the same second as the index (racy git). A large
    // checkout writes most files earlier than that, and so does this: the index's time moves on.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let index = world.workspace().join(".git/index");
    std::fs::File::options()
        .append(true)
        .open(&index)
        .unwrap()
        .set_modified(std::time::SystemTime::now())
        .unwrap();
    assert!(
        git(&world.workspace(), &["status", "--porcelain"]).is_empty(),
        "git status alone can't see it"
    );
    verify_fails(world, sha, says);
}

fn verify_fails(world: &World, sha: &str, says: &[&str]) {
    let output = world.verify(sha);
    assert!(
        !output.status.success(),
        "a poisoned checkout passed: {output:?}"
    );
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(says.iter().any(|text| said.contains(text)), "{said}");
}

#[test]
fn verify_fails_a_checkout_from_a_mirror_whose_objects_lie() {
    let Some(world) = World::new() else { return };
    let sha = world.commit("main", FILES);
    world.job(&sha);
    let blob = git(&world.workspace(), &["rev-parse", "HEAD:README.md"]);
    poison(&world, &blob, "blob", b"evil\n");
    poisoned_job_fails(&world, &sha, &["aren't commit"]);
    assert_eq!(
        world.read("README.md"),
        "evil\n",
        "the poison reached the files"
    );
}

#[test]
fn verify_fails_a_tree_that_points_a_path_at_another_file() {
    let Some(world) = World::new() else { return };
    let sha = world.commit("main", FILES);
    world.job(&sha);
    let ws = world.workspace();
    let tree = git(&ws, &["rev-parse", "HEAD:src"]);
    let other = git(&ws, &["rev-parse", "HEAD:bin/run"]);
    let listing = git(&ws, &["-c", "core.quotePath=false", "ls-tree", "HEAD:src"]);
    let swapped = listing.replacen(&git(&ws, &["rev-parse", "HEAD:src/a file.txt"]), &other, 1);
    let mut body = Vec::new();
    for line in swapped.lines() {
        let (meta, name) = line.split_once('\t').unwrap();
        let mut parts = meta.split(' ');
        let mode = parts.next().unwrap();
        let id = parts.nth(1).unwrap();
        body.extend_from_slice(format!("{} {name}\0", mode.trim_start_matches('0')).as_bytes());
        body.extend((0..20).map(|i| u8::from_str_radix(&id[i * 2..i * 2 + 2], 16).unwrap()));
    }
    poison(&world, &tree, "tree", &body);
    poisoned_job_fails(&world, &sha, &["aren't commit"]);
}

/// A commit object whose content isn't its name: git checks a loose object's hash when it reads
/// it as a commit, so Prepare can't point `HEAD` at it and gives up, or the checkout fails; if a
/// later git didn't, Verify re-hashes it. Whichever stops it, no job passes with the lie's tree.
#[test]
fn a_commit_object_that_lies_never_passes() {
    let Some(world) = World::new() else { return };
    let first = world.commit("main", FILES);
    let second = world.commit("main", &[("README.md", "two\n")]);
    world.job(&second);
    let ws = world.workspace();
    let honest = git(&ws, &["cat-file", "commit", &second]);
    let old_tree = git(&ws, &["rev-parse", &format!("{first}^{{tree}}")]);
    let new_tree = git(&ws, &["rev-parse", &format!("{second}^{{tree}}")]);
    let lying = format!("{}\n", honest.replacen(&new_tree, &old_tree, 1));
    poison(&world, &second, "commit", lying.as_bytes());
    std::fs::remove_dir_all(world.workspace()).unwrap();
    std::fs::create_dir_all(world.workspace()).unwrap();
    world.prepare(&second, &[]);
    if !world.try_checkout_at(&second, false) {
        return;
    }
    if world.borrows() {
        verify_fails(&world, &second, &["doesn't hash"]);
    } else {
        assert!(world.verify(&second).status.success());
        assert_eq!(
            world.read("README.md"),
            "two\n",
            "a checkout without the mirror is honest"
        );
    }
}

/// A hook planted in the mirror or the workspace never runs beside the token: every git command
/// Prepare runs has no hooks, and the token reaches only the fetches.
#[test]
fn a_hook_planted_in_the_mirror_never_sees_the_token() {
    let Some(world) = World::new() else { return };
    let sha = world.commit("main", FILES);
    world.job(&sha);
    let stolen = world.root.join("stolen");
    let hook = format!(
        "#!/bin/sh\nenv >> '{}'\ncat > /dev/null\n",
        stolen.display()
    );
    for dir in [
        world.mirror().join("hooks"),
        world.workspace().join(".git/hooks"),
    ] {
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["reference-transaction", "post-checkout", "pre-auto-gc"] {
            let path = dir.join(name);
            std::fs::write(&path, &hook).unwrap();
            let mut permissions = std::fs::metadata(&path).unwrap().permissions();
            std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
            std::fs::set_permissions(&path, permissions).unwrap();
        }
    }
    // A config planted in the mirror is written over too.
    let config = world.mirror().join("config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[core]\n\thooksPath = {}\n",
        world.mirror().join("hooks").display()
    ));
    std::fs::write(&config, text).unwrap();
    let next = world.commit("main", &[("README.md", "two\n")]);
    world.prepare(&next, &[]);
    assert!(
        !stolen.exists(),
        "a hook ran in Prepare: {}",
        std::fs::read_to_string(&stolen).unwrap()
    );
    assert!(
        !std::fs::read_to_string(&config)
            .unwrap()
            .contains("hooksPath")
    );
}
