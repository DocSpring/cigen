//! `scripts/on-dev clean --merged` removes the copies this machine made (their `.on-dev-owner`
//! names it) of worktrees that are gone, or done: clean, merged into origin/main and not its tip.
//! It keeps a main checkout's copy, an unmerged, dirty or freshly branched worktree's, one a lease
//! names, one whose worktree holds a run's lock, another clone's open worktree's, a copy another
//! machine made (even one whose name starts with this machine's) and a copy with no owner. It runs
//! against `local` with a temporary HOME, and a fake `fleetlayer` whose lease list names one copy.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// `command` with none of the caller's environment but `PATH`, `HOME` and `TMPDIR`, as in
/// `tests/on_dev_kinds.rs`: the commit hook's `GIT_DIR` or an on-dev slot's variables would
/// change what git or on-dev does here.
fn isolated(command: &mut Command) -> &mut Command {
    command.env_clear();
    for name in ["PATH", "HOME", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = isolated(&mut Command::new("git"))
        .args(["-c", "user.email=a@b", "-c", "user.name=a"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn commit(dir: &Path, file: &str) {
    fs::write(dir.join(file), format!("{file}\n")).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-qm", file]);
}

/// A repository at `path` on branch `trunk`, with origin/main at its first commit.
fn repository(path: &Path) -> PathBuf {
    fs::create_dir_all(path).unwrap();
    git(path, &["init", "-q", "-b", "trunk"]);
    commit(path, "a");
    git(path, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    PathBuf::from(git(path, &["rev-parse", "--show-toplevel"]))
}

/// A worktree of `repo` named `name`, beside it, on a branch of its own: its path as git gives it.
fn worktree(repo: &Path, name: &str) -> PathBuf {
    let path = repo.parent().unwrap().join(name);
    git(
        repo,
        &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()],
    );
    PathBuf::from(git(&path, &["rev-parse", "--show-toplevel"]))
}

fn on_dev(dir: &Path, home: &Path, bin: &Path, args: &[&str]) -> String {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/on-dev");
    let output = isolated(&mut Command::new("sh"))
        .arg(script)
        .args(args)
        .current_dir(dir)
        .env("HOME", home)
        .env(
            "PATH",
            format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
        )
        .env("CIGEN_DEV_HOST", "local local-kind")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn clean_merged_removes_only_this_machines_finished_and_gone_copies() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let repo = repository(&dir.path().join("main"));
    let merged = worktree(&repo, "merged");
    let open = worktree(&repo, "open");
    commit(&open, "b");
    let dirty = worktree(&repo, "dirty");
    fs::write(dirty.join("a"), "changed\n").unwrap();
    let leased = worktree(&repo, "leased");
    let locked = worktree(&repo, "locked");
    // A worker's lock, on this machine for every clone, naming the checkout its run is from.
    let locks = home.join(".local/state/cigen-on-dev/locks/local-worker");
    fs::create_dir_all(&locks).unwrap();
    fs::write(locks.join("pid"), std::process::id().to_string()).unwrap();
    let top = git(&locked, &["rev-parse", "--show-toplevel"]);
    fs::write(locks.join("dir"), format!("{top}\n")).unwrap();
    // origin/main moves on, so the worktrees above are merged but not at its tip, as after a merge.
    commit(&repo, "c");
    // And on again, past the main checkout too, which is kept as the main checkout alone. A worktree
    // branched at that tip is kept as fresh.
    let tip = git(
        &repo,
        &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "e"],
    );
    git(&repo, &["update-ref", "refs/remotes/origin/main", &tip]);
    let fresh = repo.parent().unwrap().join("fresh");
    let fresh_arg = fresh.to_str().unwrap();
    git(
        &repo,
        &["worktree", "add", "-q", "-b", "fresh", fresh_arg, &tip],
    );
    let fresh = PathBuf::from(git(&fresh, &["rev-parse", "--show-toplevel"]));
    // Another clone of the project, with an open worktree: never "gone" to this one.
    let clone = repository(&dir.path().join("clone"));
    let clone_open = worktree(&clone, "clone-open");
    commit(&clone_open, "d");

    let machine = String::from_utf8(
        isolated(&mut Command::new("sh"))
            .args(["-c", "hostname -s 2> /dev/null || hostname"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    let checkouts = home.join(".cache/cigen-on-dev/checkouts");
    let gone = dir.path().join("gone");
    let mut copies: Vec<(String, Option<(String, &Path)>)> = [
        ("main", &repo),
        ("merged", &merged),
        ("open", &open),
        ("dirty", &dirty),
        ("leased", &leased),
        ("locked", &locked),
        ("fresh", &fresh),
        ("clone-open", &clone_open),
        ("gone", &gone),
    ]
    .into_iter()
    .map(|(name, path)| {
        let owner = (machine.clone(), path.as_path());
        (format!("{machine}-{name}"), Some(owner))
    })
    .collect();
    // A machine whose name starts with this one's, another machine, and a copy from before owners.
    let prefixed = format!("{machine}-box-2");
    copies.push((format!("{prefixed}-gone"), Some((prefixed, &gone))));
    copies.push(("elsewhere-gone".into(), Some(("elsewhere".into(), &gone))));
    copies.push((format!("{machine}-unowned"), None));
    for (name, owner) in &copies {
        let copy = checkouts.join(name);
        fs::create_dir_all(copy.join("target")).unwrap();
        if let Some((host, path)) = owner {
            let text = format!("{host}\n{}\n", path.display());
            fs::write(copy.join(".on-dev-owner"), text).unwrap();
        }
    }

    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("fleetlayer");
    cigen_mockci::write_executable(
        &fake,
        &format!("#!/bin/sh\necho \"held #1 x: cigen on-dev: 'true' ({machine}-leased)\"\n"),
    )
    .unwrap();
    // Workers' targets: this machine's idle one goes, unless a run holds its lock here or on the
    // box. A recent one stays, and so does another machine's, even one whose name starts with
    // this machine's: the target's `.on-dev-owner` says whose it is.
    let targets = home.join(".cache/cigen-on-dev/targets");
    let slug = machine.to_lowercase();
    let held = home.join(format!(".local/state/cigen-on-dev/locks/local-{slug}-held"));
    fs::create_dir_all(&held).unwrap();
    fs::write(held.join("pid"), std::process::id().to_string()).unwrap();
    // A run from another clone or machine holds the box's lock of `boxheld`, where there's flock.
    let box_locks = home.join(".cache/cigen-on-dev/locks");
    fs::create_dir_all(&box_locks).unwrap();
    let flock = isolated(&mut Command::new("flock"))
        .arg(box_locks.join(format!("{slug}-boxheld")))
        .args(["sleep", "60"])
        .spawn()
        .ok();
    if flock.is_some() {
        let lock = box_locks.join(format!("{slug}-boxheld"));
        // flock creates the file before it locks it: wait until another flock can't take it.
        while isolated(&mut Command::new("flock"))
            .args(["-n", lock.to_str().unwrap(), "true"])
            .status()
            .unwrap()
            .success()
        {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    let prefixed = format!("{machine}-box-2");
    let mut slots = vec![
        (format!("{slug}-idle"), &machine, true),
        (format!("{slug}-used"), &machine, false),
        (format!("{slug}-held"), &machine, true),
        (format!("{slug}-box-2-idle"), &prefixed, true),
    ];
    if flock.is_some() {
        slots.push((format!("{slug}-boxheld"), &machine, true));
    }
    for (slot, owner, idle) in slots {
        let target = targets.join(slot);
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join(".on-dev-owner"), format!("{owner}\n")).unwrap();
        let stamp = target.join(".on-dev-used");
        fs::write(&stamp, "").unwrap();
        if idle {
            let old = isolated(&mut Command::new("touch"))
                .args(["-t", "202001010000"])
                .arg(&stamp)
                .status();
            assert!(old.unwrap().success());
        }
    }
    fs::create_dir_all(targets.join("elsewhere-idle")).unwrap();
    let said = on_dev(&repo, &home, &bin, &["clean", "--merged"]);
    if let Some(mut flock) = flock {
        flock.kill().unwrap();
        flock.wait().unwrap();
    }
    let mut kept: Vec<String> = fs::read_dir(&targets)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    kept.sort();
    let mut expected = vec![
        format!("{slug}-held"),
        format!("{slug}-used"),
        format!("{slug}-box-2-idle"),
        "elsewhere-idle".into(),
    ];
    if box_locks.join(format!("{slug}-boxheld")).exists() {
        expected.push(format!("{slug}-boxheld"));
    }
    expected.sort();
    assert_eq!(kept, expected, "{said}");
    let unowned = format!("keeping {machine}-unowned on local");
    assert!(said.contains(&unowned), "{said}");

    let mut left: Vec<String> = fs::read_dir(&checkouts)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    let removed = [format!("{machine}-merged"), format!("{machine}-gone")];
    let mut expected: Vec<String> = copies
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !removed.contains(name))
        .collect();
    expected.sort();
    assert_eq!(left, expected);

    // A sync writes the owner: this machine and the worktree's path. The copy itself doesn't matter
    // here, so a no-op `rsync` stands in (CI's container has none).
    let rsync = bin.join("rsync");
    cigen_mockci::write_executable(&rsync, "#!/bin/sh\n").unwrap();
    on_dev(&fresh, &home, &bin, &["sync"]);
    let owner = checkouts.join(format!("{machine}-fresh/.on-dev-owner"));
    let expected = format!("{machine}\n{}\n", fresh.display());
    assert_eq!(fs::read_to_string(owner).unwrap(), expected);
}
