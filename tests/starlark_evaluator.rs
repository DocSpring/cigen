//! #648: cigen runs `cigen-starlark` on the `.star` files of a `.cigen/` config. These tests
//! drive the protocol through the real binary: what comes back, what the evaluator may read
//! (the config's `.star` files and the project's tracked files, all through cigen), and how a
//! missing or mismatched evaluator fails.

mod support;

use cigen::config::starlark::{Registration, evaluate_with};
use cigen::config::{ConfigError, ErrorCode};
use std::path::{Path, PathBuf};
use support::fixture_repo::FixtureRepo;

fn binary() -> PathBuf {
    support::plugin_dir().join(cigen::plugin::starlark_binary())
}

fn evaluate(repo: &FixtureRepo) -> Result<Vec<Registration>, ConfigError> {
    evaluate_with(&repo.path().join(".cigen"), &binary())
}

fn failure(repo: &FixtureRepo) -> ConfigError {
    let error = evaluate(repo).unwrap_err();
    assert_eq!(error.code, ErrorCode::StarlarkError, "{error}");
    error
}

fn yaml(text: &str) -> serde_yaml::Value {
    serde_yaml::from_str(text).unwrap()
}

/// An invented project: a test suite split into shards.
fn project() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write("suite/shards.txt", "unit\nfeature\n")
        .write(".gitignore", "build/\n");
    repo
}

#[test]
fn entries_and_their_helpers_register_config() {
    let repo = project();
    repo.write(
        ".cigen/shards.star",
        r#"
load("//lib/suite.star", "shard_job")
for name in repo.read("suite/shards.txt").splitlines():
    shard_job(name)
cigen.workflow("ci", on = {"push": None})
"#,
    )
    .write(
        ".cigen/lib/suite.star",
        r#"
def shard_job(name, retries = 2):
    cigen.job("ci", "test/" + name, image = "node:latest", retries = retries,
              steps = [{"run": "npm test -- " + name}])
"#,
    )
    .write(
        ".cigen/lint.star",
        r#"cigen.command("lint", run = "npm run lint")"#,
    );
    repo.commit("star");
    let dir = repo.path().join(".cigen");
    let registrations = evaluate(&repo).unwrap();
    let paths: Vec<String> = registrations.iter().map(|r| r.path.join(".")).collect();
    assert_eq!(
        paths,
        [
            "commands.lint",
            "workflows.ci.jobs.test/unit",
            "workflows.ci.jobs.test/feature",
            "workflows.ci"
        ]
    );
    let unit = &registrations[1];
    assert_eq!(
        unit.value,
        yaml("image: node:latest\nretries: 2\nsteps:\n  - run: npm test -- unit\n")
    );
    // An int comes back as a number, not text.
    assert!(unit.value["retries"].is_u64());
    // Where it was made: the helper's call to `cigen.job`.
    assert_eq!(unit.file, dir.join("lib/suite.star"));
    assert_eq!(unit.line, Some(3));
    assert_eq!(registrations[0].file, dir.join("lint.star"));
}

#[test]
fn a_config_without_star_files_needs_no_evaluator() {
    let repo = project();
    let registrations =
        evaluate_with(&repo.path().join(".cigen"), Path::new("/nonexistent")).unwrap();
    assert!(registrations.is_empty());
}

#[test]
fn star_files_without_the_evaluator_fail_loudly() {
    let repo = project();
    repo.write(".cigen/jobs.star", "");
    let missing = repo
        .path()
        .join("bin")
        .join(cigen::plugin::starlark_binary());
    let error = evaluate_with(&repo.path().join(".cigen"), &missing).unwrap_err();
    assert_eq!(error.code, ErrorCode::StarlarkError);
    assert_eq!(error.file, Some(repo.path().join(".cigen/jobs.star")));
    assert!(
        error.message.contains(&missing.display().to_string()),
        "{error}"
    );
    assert!(error.suggestion.unwrap().contains("install.sh"));
}

/// The evaluator speaks first; cigen refuses any version but its own before sending anything.
#[cfg(unix)]
#[test]
fn an_evaluator_of_another_version_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let repo = project();
    repo.write(".cigen/jobs.star", "");
    let fake = repo.path().join("cigen-starlark");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho '{\"hello\":{\"protocol\":1,\"version\":\"0.0.1\"}}'\ncat >/dev/null\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let error = evaluate_with(&repo.path().join(".cigen"), &fake).unwrap_err();
    assert_eq!(error.code, ErrorCode::StarlarkError);
    let ours = env!("CARGO_PKG_VERSION");
    assert!(
        error
            .message
            .contains(&format!("cigen-starlark 0.0.1, and this is cigen {ours}")),
        "{error}"
    );
    assert!(error.suggestion.unwrap().contains("Reinstall"));
}

/// `repo.*` sees what git tracks: an untracked or ignored file that matches changes nothing.
#[test]
fn repo_sees_only_tracked_files() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        r#"
cigen.command("files", run = " ".join(repo.glob("suite/**")),
              exists = [repo.exists("suite/shards.txt"), repo.exists("suite/local.txt")])
"#,
    );
    repo.commit("star");
    let before = evaluate(&repo).unwrap();
    repo.write("suite/local.txt", "browser\n")
        .write("build/suite/out.txt", "");
    assert_eq!(evaluate(&repo).unwrap(), before);
    assert_eq!(
        before[0].value,
        yaml("exists: [true, false]\nrun: suite/shards.txt\n")
    );

    repo.write(".cigen/jobs.star", r#"repo.read("suite/local.txt")"#);
    let error = failure(&repo);
    assert!(error.message.contains("git doesn't track it"), "{error}");
}

#[test]
fn yaml_decode_reads_yaml_as_config_files_are_read() {
    let repo = project();
    repo.write("suite/defaults.yml", "image: node:latest\nretries: 3\n")
        .write(
            ".cigen/jobs.star",
            r#"
defaults = yaml.decode(repo.read("suite/defaults.yml"))
cigen.template("suite", retries = defaults["retries"], image = defaults["image"])
"#,
        );
    repo.commit("star");
    assert_eq!(
        evaluate(&repo).unwrap()[0].value,
        yaml("image: node:latest\nretries: 3\n")
    );
}

#[test]
fn a_float_is_refused_at_its_key() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        r#"cigen.job("ci", "test", parallelism = 1.5)"#,
    );
    let error = failure(&repo);
    assert!(
        error
            .message
            .contains("`workflows.ci.jobs.test.parallelism` is the float 1.5"),
        "{error}"
    );
    assert_eq!(error.file, Some(repo.path().join(".cigen/jobs.star")));
    assert_eq!(error.line.map(|line| line.get()), Some(1));
}

#[test]
fn a_load_cycle_is_an_error_naming_it() {
    let repo = project();
    repo.write(".cigen/jobs.star", r#"load("//lib/a.star", "a")"#)
        .write(".cigen/lib/a.star", "load(\"b.star\", \"b\")\na = 1\n")
        .write(".cigen/lib/b.star", "load(\"a.star\", \"a\")\nb = 1\n");
    let error = failure(&repo);
    assert!(
        error.message.contains(
            "these files load each other in a cycle: lib/a.star -> lib/b.star -> lib/a.star"
        ),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn a_load_through_a_link_is_refused() {
    let repo = project();
    repo.write(".cigen/jobs.star", r#"load("//shared/a.star", "a")"#)
        .write("shared/a.star", "a = 1\n");
    std::os::unix::fs::symlink(
        repo.path().join("shared"),
        repo.path().join(".cigen/shared"),
    )
    .unwrap();
    let error = failure(&repo);
    assert!(error.message.contains("goes through the link"), "{error}");
}

#[test]
fn a_loop_past_the_tick_budget_says_what_to_look_for() {
    let repo = project();
    repo.write(".cigen/jobs.star", "for i in range(100000000):\n    pass\n");
    let error = failure(&repo);
    assert!(
        error.suggestion.unwrap().contains("1000000 ticks"),
        "{}",
        error.message
    );
}

/// `print` goes to stderr, outside the protocol on stdout.
#[test]
fn print_leaves_the_protocol_alone() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        "print('{\"done\": {}}')\ncigen.command(\"a\", run = \"true\")\n",
    );
    assert_eq!(evaluate(&repo).unwrap().len(), 1);
}
