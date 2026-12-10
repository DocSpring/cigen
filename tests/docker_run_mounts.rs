//! A container given part of the project (#619): `docker run -v "$GITHUB_WORKSPACE:/w" img
//! /w/ci/test.sh` runs a script cigen otherwise never reads. Each case edits the script the
//! container runs and asserts the job's hash changes, so the job runs; the controls (an image
//! run with no mount, a mount outside the project, a named volume) leave the hash as it was. The
//! runner's own folders (`$RUNNER_TEMP`) are tested on the parser (`steps/docker/mounts`): the
//! strict reader refuses them in a step's words today, so such a job always runs.

mod support;

use std::path::Path;

/// A repository whose job `test` declares `src/**` and runs `command`, for `provider` (`github`,
/// `circleci`, or `circleci:<working directory>`).
fn repo_for(command: &str, provider: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let status = cigen::git::command(root).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    let quoted = command.replace('\'', "''");
    let skip = if provider == "github" {
        "    skip: planner\n"
    } else {
        ""
    };
    // `circleci:/tmp/project`: CircleCI, with that working directory.
    let (provider, working) = match provider.split_once(':') {
        Some((provider, dir)) => (
            provider,
            format!("        circleci:\n          working_directory: {dir}\n"),
        ),
        None => (provider, String::new()),
    };
    let config = format!(
        "provider: {provider}\nworkflows:\n  ci:\n{skip}    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n{working}        steps:\n          - run: '{quoted}'\n"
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
    outcome_for(command, script, "github")
}

fn outcome_for(command: &str, script: &str, provider: &str) -> Outcome {
    let dir = repo_for(command, provider);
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
        "docker run --rm --mount type=bind,source=./app,target=/w alpine sh /w/run.sh",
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

/// Round 2 of #629's review: each of these skipped. A `..` from outside the project, a folder
/// holding CircleCI's working directory, a `)` in quotes inside `$( )`, nested backticks, a
/// committed link out of the project, and a Windows drive.
#[test]
fn a_mount_that_may_climb_back_into_the_project_always_runs() {
    for command in [
        r#"docker run --rm -v "/tmp/../home/runner/work/r/r:/w" alpine sh /w/ci/test.sh"#,
        "docker run --rm -v /var/../home/runner:/h alpine ls /h",
        r"docker run --rm -v D:\a\r\r:/w alpine sh /w/ci/test.sh",
        "docker run --rm -v /d/a/r/r:/w alpine sh /w/ci/test.sh",
    ] {
        assert_ne!(outcome(command, "ci/test.sh"), Outcome::Same, "{command}");
    }
    for (command, provider) in [
        (
            "docker run --rm -v /tmp/../home/circleci/project:/w alpine ls /w",
            "circleci",
        ),
        ("docker run --rm -v /tmp/..:/w alpine ls /w", "circleci"),
        (
            "docker run --rm -v /tmp:/t alpine ls /t",
            "circleci:/tmp/project",
        ),
        (
            "docker run --rm -v /usr/src:/t alpine ls /t",
            "circleci:/usr/src/app",
        ),
    ] {
        assert_ne!(
            outcome_for(command, "ci/test.sh", provider),
            Outcome::Same,
            "{command}"
        );
    }
}

#[test]
fn a_quoted_parenthesis_or_nested_backtick_hides_no_run() {
    for command in [
        "X=$(echo \')\' ; docker run --rm -v ./ci:/w alpine sh /w/test.sh)",
        r#"X=$(echo ")" ; docker run --rm -v ./ci:/w alpine sh /w/test.sh)"#,
        "X=$(echo \'(\' ; docker run --rm -v ./ci:/w alpine sh /w/test.sh)",
        r"X=`echo \`docker run --rm -v ./ci:/w alpine sh /w/test.sh\``",
        "X=$((cd . && docker run --rm -v ./ci:/w alpine sh /w/test.sh))",
    ] {
        assert_ne!(outcome(command, "ci/test.sh"), Outcome::Same, "{command}");
    }
}

#[test]
fn a_mount_through_a_link_out_of_the_project_always_runs() {
    #[cfg(unix)]
    for (link, target) in [("up", ".."), ("rootlink", "/")] {
        let command = format!("docker run --rm -v ./{link}:/w alpine ls /w");
        let dir = repo_for(&command, "github");
        std::os::unix::fs::symlink(target, dir.path().join(link)).unwrap();
        let status = cigen::git::command(dir.path())
            .args(["add", "-A"])
            .status()
            .unwrap();
        assert!(status.success());
        let before = hash(dir.path());
        write(dir.path(), "ci/test.sh", "echo two\n");
        assert_ne!(before, hash(dir.path()), "{link} -> {target}");
    }
}
