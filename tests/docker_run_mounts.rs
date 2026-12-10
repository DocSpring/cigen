//! A container given part of the project (#619): `docker run -v "$GITHUB_WORKSPACE:/w" img
//! /w/ci/test.sh` runs a script cigen otherwise never reads. Each case edits the script the
//! container runs and asserts the job's hash changes, so the job runs; the controls (an image
//! run with no mount, a mount outside the project, a named volume) leave the hash as it was. The
//! runner's own folders (`$RUNNER_TEMP`) are tested on the parser (`steps/docker/mounts`): the
//! strict reader refuses them in a step's words today, so such a job always runs.

mod support;

use std::path::Path;

/// A repository whose job `test` declares `src/**` and runs `command`.
fn repo(command: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let status = cigen::git::command(root).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    let quoted = command.replace('\'', "''");
    let config = format!(
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: '{quoted}'\n"
    );
    write(root, "cigen.yml", &config);
    write(root, "src/lib.rs", "pub fn f() {}\n");
    write(root, "ci/test.sh", "echo one\n");
    write(root, "app/run.sh", "echo one\n");
    git(&["add", "-A"]);
    dir
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `cigen hash --job test`'s output.
fn hash(root: &Path) -> String {
    let output = support::cigen()
        .current_dir(root)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// What editing `script` does to the hash of a job that runs `command`.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// The hash changes, so the job runs.
    Changed,
    /// The hash is the same, so the job skips.
    Same,
    /// The hash differs every time: cigen can't hash the job, so it always runs.
    Unhashable,
}

fn outcome(command: &str, script: &str) -> Outcome {
    let dir = repo(command);
    let before = hash(dir.path());
    if before != hash(dir.path()) {
        return Outcome::Unhashable;
    }
    write(dir.path(), script, "echo two\n");
    if before == hash(dir.path()) {
        Outcome::Same
    } else {
        Outcome::Changed
    }
}

#[test]
fn editing_a_script_in_a_mounted_project_folder_makes_the_job_run() {
    for (command, script) in [
        (
            r#"docker run --rm -v "${{ github.workspace }}:/w" alpine sh /w/ci/test.sh"#,
            "ci/test.sh",
        ),
        (
            r#"docker run --rm -v "$GITHUB_WORKSPACE:/w" alpine sh /w/ci/test.sh"#,
            "ci/test.sh",
        ),
        (
            r#"docker run --rm -v "$GITHUB_WORKSPACE/app:/w" alpine sh /w/run.sh"#,
            "app/run.sh",
        ),
        (
            "docker run --rm -v ./app:/w alpine sh /w/run.sh",
            "app/run.sh",
        ),
        (
            r#"docker run --rm -v "$PWD:/w" -w /w alpine sh ci/test.sh"#,
            "ci/test.sh",
        ),
        (
            r#"docker run --rm --volume="$(pwd)/app:/w" alpine sh /w/run.sh"#,
            "app/run.sh",
        ),
        (
            "docker run --rm --mount type=bind,source=./app,target=/w alpine sh /w/run.sh",
            "app/run.sh",
        ),
        (
            "docker run --rm -itv ./app:/w alpine sh /w/run.sh",
            "app/run.sh",
        ),
        (
            "podman run --rm -v .:/w:Z alpine sh /w/ci/test.sh",
            "ci/test.sh",
        ),
        (
            "docker container create -v ./app:/w alpine sh /w/run.sh",
            "app/run.sh",
        ),
        (
            "sudo docker run --rm -v ./ci/test.sh:/t.sh alpine sh /t.sh",
            "ci/test.sh",
        ),
    ] {
        // The strict reader refuses some of these spellings (`$PWD`, `--mount`) before the mount
        // is read, so the job always runs: never the same hash.
        assert_ne!(outcome(command, script), Outcome::Same, "{command}");
    }
}

#[test]
fn a_container_with_no_project_mount_leaves_the_hash_as_it_was() {
    for command in [
        "docker run --rm alpine echo hi",
        "docker run --rm -v /tmp/cache:/c alpine ls /c",
        "docker run --rm -v cargo-cache:/usr/local/cargo alpine ls",
        "docker run --rm -v /data alpine ls",
        "docker run --rm --mount type=tmpfs,target=/c alpine ls",
    ] {
        assert_eq!(outcome(command, "ci/test.sh"), Outcome::Same, "{command}");
    }
}

/// A mount whose source cigen can't place makes the job run every time: its hash is a value
/// used once.
#[test]
fn a_mount_cigen_cant_place_makes_the_job_always_run() {
    for command in [
        r#"docker run --rm -v "$SRC:/w" alpine sh /w/ci/test.sh"#,
        "docker run --rm --volumes-from builder alpine ls",
        "docker run --rm -v ../../elsewhere:/w alpine ls",
    ] {
        assert_eq!(
            outcome(command, "ci/test.sh"),
            Outcome::Unhashable,
            "{command}"
        );
    }
}
