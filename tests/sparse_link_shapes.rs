//! #516's review: two shapes a sparse planner couldn't hash where a full checkout could, so their
//! jobs always ran under sparse. A local action reached through a link to its folder
//! (`uses: ./acts/check`, `acts -> .github/actions`), and a step's script through a link to a
//! submodule's folder (`sh sublink/run.sh`, `sublink -> vendor/sub`), with the link, the folder
//! and the submodule left out. Both now resolve from git as a full checkout does: the hashes
//! agree, and a change to what the job runs moves them.
#![cfg(unix)]

mod support;

use std::os::unix::fs::symlink;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, serve};

const ACTION: &str = "runs:\n  using: composite\n  steps:\n    - run: sh \"$GITHUB_ACTION_PATH/run.sh\" x\n      shell: sh\n";

fn origin(job: &str) -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", job)
        .write("docs/readme.md", "docs\n")
        .write(".github/actions/check/action.yml", ACTION)
        .write(".github/actions/check/run.sh", "echo check v1\n");
    symlink(".github/actions", origin.path().join("acts")).unwrap();
    serve(&origin);
    origin.commit("initial");
    origin
}

/// `cigen hash --job test` in `dir`, warning of no value used once.
fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let warned = String::from_utf8_lossy(&output.stderr);
    assert!(!warned.contains("used once"), "{warned}");
    String::from_utf8(output.stdout).unwrap()
}

/// The full and sparse hashes (the sparse checkout keeping `keep`), which must agree.
fn both(origin: &FixtureRepo, keep: &[&str]) -> String {
    let full = PartialClone::new(origin, &["/*"], false);
    let sparse = PartialClone::new(origin, keep, true);
    assert!(!sparse.path().join(".github").exists());
    let full_hash = hash(&full.path());
    assert_eq!(full_hash, hash(&sparse.path()), "full and sparse");
    full_hash
}

#[test]
fn a_local_action_through_a_linked_folder_hashes_as_in_full() {
    let origin = origin("inputs: \"docs/**\"\nsteps:\n  - uses: ./acts/check\n");
    // The link left out, and kept: either way it's read as in a full checkout.
    for keep in [&["/.cigen/"][..], &["/.cigen/", "/acts"]] {
        let before = both(&origin, keep);
        origin.write(".github/actions/check/run.sh", &format!("echo {keep:?}\n"));
        origin.commit("action script");
        assert_ne!(before, both(&origin, keep), "editing the action's script");
    }
}

#[test]
fn a_script_through_a_link_to_a_submodule_hashes_as_in_full() {
    let sub = FixtureRepo::new();
    sub.write("run.sh", "echo v1\n");
    sub.commit("v1");
    let origin = origin("inputs: \"docs/**\"\nsteps:\n  - run: sh sublink/run.sh\n");
    let url = sub.path().to_string_lossy().into_owned();
    let add = [
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--quiet",
    ];
    origin.git_output(&[&add[..], &[url.as_str(), "vendor/sub"]].concat());
    symlink("vendor/sub", origin.path().join("sublink")).unwrap();
    origin.commit("submodule and link");
    // The link on disk, the submodule it leads to left out: it's inside the project.
    let keep = &["/.cigen/", "/sublink"];
    assert!(
        !PartialClone::new(&origin, keep, true)
            .path()
            .join("vendor/sub")
            .exists()
    );
    let before = both(&origin, keep);
    sub.write("run.sh", "echo v2\n");
    sub.commit("v2");
    let update = [
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "--quiet",
    ];
    origin.git_output(&[&update[..], &["--remote", "vendor/sub"]].concat());
    origin.commit("pin v2");
    assert_ne!(before, both(&origin, keep), "a new pin");
}
