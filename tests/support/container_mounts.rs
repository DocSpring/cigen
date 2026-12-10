//! A repository whose one job runs a container command, and what editing a project file does
//! to its hash: for the `docker_run_mounts*` tests (#619).

use std::path::Path;

/// A repository whose job `test` declares `src/**` and runs `command`, for `provider` (`github`,
/// `circleci`, or `circleci:<working directory>`).
pub fn repo_for(command: &str, provider: &str) -> tempfile::TempDir {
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

pub fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `cigen hash --job test`'s output.
pub fn hash(root: &Path) -> String {
    let output = super::cigen()
        .current_dir(root)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// What editing `script` does to the hash of a job that runs `command`.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The hash changes, so the job runs.
    Changed,
    /// The hash is the same, so the job skips.
    Same,
    /// The hash differs every time: cigen can't hash the job, so it always runs.
    Unhashable,
}

pub fn outcome(command: &str, script: &str) -> Outcome {
    outcome_for(command, script, "github")
}

pub fn outcome_for(command: &str, script: &str, provider: &str) -> Outcome {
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
