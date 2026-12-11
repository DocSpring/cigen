//! Helpers for the compose tests (`tests/compose_routes.rs`, `tests/compose_env.rs`): a job
//! whose steps run compose among given files, and what editing one does to its hash.

pub use super::container_mounts::Outcome;
use super::container_mounts::{hash, write};

/// What editing `edited` does to the hash of job `test`, whose lines below `test:` (indented
/// eight spaces) are `body`, among `files`.
pub fn outcome(body: &str, files: &[(&str, &str)], edited: &str) -> Outcome {
    outcome_for("github", body, files, edited)
}

/// [`outcome`] for `provider` (GitHub with its planner, or CircleCI).
pub fn outcome_for(provider: &str, body: &str, files: &[(&str, &str)], edited: &str) -> Outcome {
    outcome_with(provider, "", body, files, edited)
}

/// [`outcome_for`] with `top` (top-level keys) in the config too.
pub fn outcome_with(
    provider: &str,
    top: &str,
    body: &str,
    files: &[(&str, &str)],
    edited: &str,
) -> Outcome {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let status = cigen::git::command(root).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    let skip = if provider == "github" {
        "    skip: planner\n"
    } else {
        ""
    };
    // A CircleCI job that names its own `docker` images takes no `image`.
    let image = if body.contains("docker:") {
        ""
    } else {
        "        image: rust:latest\n"
    };
    let config = format!(
        "provider: {provider}\n{top}workflows:\n  ci:\n{skip}    jobs:\n      test:\n{image}        \
         inputs: ['src/**']\n{body}"
    );
    write(root, "cigen.yml", &config);
    write(root, "src/lib.rs", "pub fn f() {}\n");
    write(root, "ci/test.sh", "echo one\n");
    for (path, text) in files {
        write(root, path, text);
    }
    git(&["add", "-A"]);
    let before = hash(root);
    if before != hash(root) {
        return Outcome::Unhashable;
    }
    write(root, edited, "# edited\n");
    if before == hash(root) {
        Outcome::Same
    } else {
        Outcome::Changed
    }
}

/// `steps:` running each command, one step each.
pub fn steps(commands: &[&str]) -> String {
    let mut text = "        steps:\n".to_string();
    for command in commands {
        text.push_str(&format!(
            "          - run: '{}'\n",
            command.replace('\'', "''")
        ));
    }
    text
}

/// A compose file with service `t` and `rest` below its image.
pub fn service(rest: &str) -> String {
    format!("services:\n  t:\n    image: alpine\n{rest}")
}

pub const MOUNTS_CI: &str = "    volumes: [./ci:/w]\n";

pub fn changed(body: &str, files: &[(&str, &str)], edited: &str) {
    assert_eq!(
        outcome(body, files, edited),
        Outcome::Changed,
        "{body}\n{files:?}"
    );
}

pub fn unhashable(body: &str, files: &[(&str, &str)]) {
    assert_eq!(
        outcome(body, files, "ci/test.sh"),
        Outcome::Unhashable,
        "{body}\n{files:?}"
    );
}
