//! `local_clone:`'s scripts, run as generated against real git. A "server" is a bare repository
//! reached through a `file://` URL, and each job runs Prepare, then the commands
//! `actions/checkout` runs in an existing workspace, then Verify. Whatever state the mirror is in
//! (behind, ahead, on another branch, gone, locked, or lying about an object), a job either ends
//! at exactly the commit under test or fails: never another tree.

mod support;
#[path = "local_clone/world.rs"]
mod world;

use std::process::Command;

use world::{FILES, World, git};

#[test]
fn every_job_ends_at_the_commit_under_test_whatever_the_mirror_holds() {
    let Some(world) = World::new() else { return };
    let first = world.commit("main", FILES);

    // A new workspace and a new mirror.
    let said = world.job(&first);
    assert!(said.contains("borrows objects"), "{said}");
    assert!(world.borrows());
    assert_eq!(world.read("README.md"), "one\n");

    // The mirror behind the server: Prepare fetches the new commit.
    let second = world.commit("main", &[("README.md", "two\n")]);
    world.job(&second);
    assert_eq!(world.read("README.md"), "two\n");

    // The mirror ahead of the commit under test (a rerun of an older commit).
    world.job(&first);
    assert_eq!(world.read("README.md"), "one\n");

    // Another branch's commit.
    let feature = world.commit("feature", &[("README.md", "feature\n")]);
    world.job(&feature);
    assert_eq!(world.read("README.md"), "feature\n");

    // A mirror that can't fetch (the server unreachable for Prepare only): the checkout fetches
    // what the mirror lacks itself.
    let third = world.commit("main", &[("README.md", "three\n")]);
    world.prepare(
        &third,
        &[("GITHUB_SERVER_URL", "file:///nowhere".to_string())],
    );
    world.checkout(&third);
    assert!(world.verify(&third).status.success());
    assert_eq!(world.read("README.md"), "three\n");
}

#[test]
fn a_workspace_an_earlier_job_left_dirty_is_cleaned_and_verify_fails_a_wrong_checkout() {
    let Some(world) = World::new() else { return };
    let first = world.commit("main", FILES);
    world.job(&first);
    std::fs::write(world.workspace().join("README.md"), "edited\n").unwrap();
    std::fs::write(world.workspace().join("left-behind.txt"), "x\n").unwrap();
    let second = world.commit("main", &[("README.md", "two\n")]);
    world.job(&second);
    assert!(!world.workspace().join("left-behind.txt").exists());

    // A changed file, or a checkout of another commit, fails Verify.
    std::fs::write(world.workspace().join("README.md"), "edited\n").unwrap();
    let dirty = world.verify(&second);
    assert!(!dirty.status.success(), "{dirty:?}");
    assert!(String::from_utf8_lossy(&dirty.stdout).contains("has changes"));
    git(&world.workspace(), &["checkout", "--force", "README.md"]);
    let stale = world.verify(&first);
    assert!(!stale.status.success(), "{stale:?}");
    assert!(String::from_utf8_lossy(&stale.stdout).contains("not "));
}

#[test]
fn a_mirror_that_was_deleted_or_is_locked_only_costs_time() {
    let Some(world) = World::new() else { return };
    let first = world.commit("main", FILES);
    world.job(&first);

    // The mirror deleted: the workspace's link would point nowhere, so its .git goes.
    std::fs::remove_dir_all(world.root.join("mirrors")).unwrap();
    let second = world.commit("main", &[("README.md", "two\n")]);
    let said = world.prepare(
        &second,
        &[("CIGEN_LOCAL_CLONE", "/proc/cigen-cannot".into())],
    );
    assert!(said.contains("is gone"), "{said}");
    assert!(!world.workspace().join(".git").exists());
    world.checkout(&second);
    assert!(world.verify(&second).status.success());
    world.job(&second);
    assert!(world.borrows());

    // Another job holding the lock past the timeout: Prepare gives up and the job goes on.
    let lock = format!("{}.lock", world.mirror().display());
    let mut holder = Command::new("sh")
        .args(["-c", "exec 9>\"$0\"; flock 9; exec sleep 30", lock.as_str()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let started = std::time::Instant::now();
    let said = world.prepare(&second, &[("CIGEN_LOCAL_CLONE_TIMEOUT", "1".into())]);
    holder.kill().ok();
    holder.wait().ok();
    assert!(said.contains("held the mirror"), "{said}");
    assert!(started.elapsed().as_secs() < 15, "{:?}", started.elapsed());
    world.checkout(&second);
    assert!(world.verify(&second).status.success());
}

/// A repository whose CRLF files were committed before `* text=auto` (common in older ones): the
/// honest checkout passes. Hashing into an empty index would convert the line endings and make
/// a different tree; Verify's indexes start as copies of the checkout's.
#[test]
fn crlf_files_committed_before_text_auto_pass_verify() {
    let Some(world) = World::new() else { return };
    world.commit(
        "main",
        &[("win.txt", "crlf line\r\nsecond\r\n"), ("lf.txt", "lf\n")],
    );
    let sha = world.commit("main", &[(".gitattributes", "* text=auto\n")]);
    world.job(&sha);
    world.job(&sha);
}

/// A skip-worktree bit a previous job left in the reused workspace hides a planted file from
/// git: Prepare drops that index, so the checkout writes the file again, and Verify refuses such
/// an index where Prepare didn't run (a fork's pull request).
#[test]
fn a_skip_worktree_bit_left_in_the_workspace_never_hides_a_planted_file() {
    let Some(world) = World::new() else { return };
    let sha = world.commit("main", &[("a.txt", "honest\n"), ("x", "x\n")]);
    world.job(&sha);
    let ws = world.workspace();
    let plant = || {
        git(&ws, &["update-index", "--skip-worktree", "a.txt"]);
        std::fs::write(ws.join("a.txt"), "PLANTED\n").unwrap();
    };
    plant();
    let said = world.job(&sha);
    assert!(said.contains("doesn't read"), "{said}");
    assert_eq!(world.read("a.txt"), "honest\n");

    plant();
    world.checkout(&sha);
    let output = world.verify(&sha);
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("doesn't read"));
}

#[test]
fn sparse_config_an_earlier_job_left_never_hides_a_planted_file() {
    let Some(world) = World::new() else { return };
    let sha = world.commit("main", &[("a.txt", "honest\n"), ("x", "x\n")]);
    world.job(&sha);
    let ws = world.workspace();
    let plant = || {
        // git clears the bit from a file on disk in a sparse checkout, unless told to expect them.
        git(&ws, &["config", "core.sparseCheckout", "true"]);
        git(
            &ws,
            &["config", "sparse.expectFilesOutsideOfPatterns", "true"],
        );
        git(&ws, &["update-index", "--skip-worktree", "a.txt"]);
        std::fs::write(ws.join("a.txt"), "PLANTED\n").unwrap();
    };
    // The job's checkout isn't sparse: the config doesn't make the bit expected.
    plant();
    let said = world.job(&sha);
    assert!(said.contains("doesn't read"), "{said}");
    assert_eq!(world.read("a.txt"), "honest\n");

    plant();
    world.checkout(&sha);
    let output = world.verify(&sha);
    assert!(!output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("doesn't read"));
    // A job whose checkout is sparse expects skip-worktree entries.
    let sparse = [("CIGEN_LOCAL_CLONE_SPARSE", "true".to_string())];
    let output = world.verify_with(&sha, &sparse);
    assert!(output.status.success(), "{output:?}");
}
