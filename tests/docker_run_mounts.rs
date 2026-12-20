//! A container given part of the project (#619): `docker run -v "$GITHUB_WORKSPACE:/w" img
//! /w/ci/test.sh` runs a script cigen otherwise never reads. Each case edits the script the
//! container runs and asserts the job's hash changes, so the job runs; the controls (an image
//! run with no mount, a mount outside the project, a named volume) leave the hash as it was. The
//! runner's own folders (`$RUNNER_TEMP`) are tested on the parser (`steps/docker/mounts`): the
//! strict reader refuses them in a step's words today, so such a job always runs.

mod support;

use support::container_mounts::{Outcome, outcome, outcome_for};

/// Each spelling cigen reads: the job's hash changes (it isn't merely unhashable), so the mount
/// was read.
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
        // `source=` is a mount option, not a command: the strict reader reads it (#941).
        (
            "docker run --rm --mount type=bind,source=./app,target=/w alpine sh /w/run.sh",
            "app/run.sh",
        ),
        (
            "docker run --rm --mount=type=bind,src=./app,dst=/w alpine sh /w/run.sh",
            "app/run.sh",
        ),
        (
            "sudo docker run --rm -v ./ci/test.sh:/t.sh alpine sh /t.sh",
            "ci/test.sh",
        ),
        // `.` is the step's folder.
        (
            "cd app && docker run --rm -v .:/w alpine sh /w/run.sh",
            "app/run.sh",
        ),
        // A command substitution runs too.
        (
            r#"CID=$(docker run -d -v "${{ github.workspace }}:/w" alpine sleep 600)"#,
            "ci/test.sh",
        ),
        (
            r#"echo "$(docker run --rm -v ./ci:/w alpine sh /w/test.sh)""#,
            "ci/test.sh",
        ),
    ] {
        assert_eq!(outcome(command, script), Outcome::Changed, "{command}");
    }
}

/// The strict reader refuses these spellings before the mount is read: the job always runs.
#[test]
fn a_spelling_the_strict_reader_refuses_always_runs() {
    for command in [
        r#"docker run --rm -v "$PWD:/w" -w /w alpine sh ci/test.sh"#,
        r#"docker run --rm --volume="$(pwd)/app:/w" alpine sh /w/run.sh"#,
    ] {
        assert_eq!(
            outcome(command, "ci/test.sh"),
            Outcome::Unhashable,
            "{command}"
        );
    }
}

/// On CircleCI the checkout is the working directory, however a mount spells it.
#[test]
fn mounting_the_checkout_on_circleci_makes_the_job_run() {
    for command in [
        "docker run --rm -v ~/project:/w alpine sh /w/ci/test.sh",
        "docker run --rm --volume=~/project:/w alpine sh /w/ci/test.sh",
        "docker run --rm -v /home/circleci/project:/w alpine sh /w/ci/test.sh",
        "docker run --rm -v /home/circleci/project/ci:/w alpine sh /w/test.sh",
    ] {
        assert_eq!(
            outcome_for(command, "ci/test.sh", "circleci"),
            Outcome::Changed,
            "{command}"
        );
    }
    // Any other home or absolute folder may hold the checkout there.
    for command in [
        "docker run --rm -v ~:/h alpine sh /h/project/ci/test.sh",
        "docker run --rm -v /home/circleci:/h alpine ls /h",
    ] {
        assert_ne!(
            outcome_for(command, "ci/test.sh", "circleci"),
            Outcome::Same,
            "{command}"
        );
    }
}

/// A folder that holds the checkout (the root, a home folder, a runner's work folder) can't be
/// told apart from the project: the job always runs.
#[test]
fn mounting_a_folder_that_holds_the_checkout_always_runs() {
    for command in [
        "docker run --rm -v /:/host alpine ls /host",
        "docker run --rm -v /home/runner/work/r/r:/w alpine sh /w/ci/test.sh",
        "docker run --rm -v ~:/h alpine ls /h",
        r#"docker run --rm -v "$HOME/work:/w" alpine ls /w"#,
        r#"docker run --rm -v "$PWD_SRC:/w" alpine ls /w"#,
    ] {
        assert_ne!(outcome(command, "ci/test.sh"), Outcome::Same, "{command}");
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
        // A `-v` after the image is the container's own command's, not a mount.
        "docker run --rm rust:latest cargo test -v",
        "docker run --rm alpine ls -lv",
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

/// A build inside a command substitution reads its context as surely as one outside it.
#[test]
fn a_build_in_a_command_substitution_hashes_its_context() {
    for command in ["IMG=$(docker build -q ci)", "IMG=`docker build -q ci`"] {
        assert_eq!(
            outcome(command, "ci/test.sh"),
            Outcome::Changed,
            "{command}"
        );
    }
}
