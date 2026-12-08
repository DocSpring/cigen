//! A pattern starting with `!` is an exclude in gitignore, but in a list of inputs it would be a
//! pattern of its own that matches nothing, so `['**', '!plugins/**']` would quietly be the
//! whole repository. It's an error wherever a pattern is written (a job's `inputs`, an input
//! group, `unclaimed`, `cigen hash --pattern`), pointing at the `exclude` key (#346), and a
//! module never contributes one.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const JOB: &str =
    "provider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n";

/// `cigen <args>` in `dir`: whether it succeeded, and its stderr.
fn run(dir: &Path, args: &[&str]) -> (bool, String) {
    let output = support::cigen()
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), stderr)
}

/// Each config fails `validate` and `hash` with the exclude error, in a git repository.
fn assert_refused(config: &str, label: &str) {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/main.rs", "fn main() {}\n")
        .write("plugins/chat/plugin.rb", "# chat\n");
    repo.commit("tree");
    for args in [&["validate"][..], &["hash", "--job", "check"][..]] {
        let (ok, stderr) = run(repo.path(), args);
        assert!(!ok, "{label} {args:?}: {stderr}");
        assert!(
            stderr.contains("starts with `!`"),
            "{label} {args:?}: {stderr}"
        );
        assert!(stderr.contains("exclude: ["), "{label} {args:?}: {stderr}");
    }
}

#[test]
fn a_leading_bang_in_a_jobs_inputs_is_an_error() {
    let steps = "        steps:\n          - run: make check\n";
    let config = format!("{JOB}        inputs: ['**', '!plugins/**']\n{steps}");
    assert_refused(&config, "job inputs");
}

#[test]
fn a_leading_bang_in_an_input_group_is_an_error() {
    let steps = "        steps:\n          - run: make check\n";
    let config = format!(
        "input_groups:\n  core: ['**', '!plugins/**']\n{JOB}        inputs: ['@core']\n{steps}"
    );
    assert_refused(&config, "input group");
}

#[test]
fn a_leading_bang_in_unclaimed_is_an_error() {
    let repo = FixtureRepo::new();
    let steps = "        steps:\n          - run: make check\n";
    let config = format!("unclaimed: ['!docs/']\n{JOB}        inputs: ['src/**']\n{steps}");
    repo.write("cigen.yml", &config)
        .write("src/main.rs", "fn main() {}\n");
    repo.commit("tree");
    let (ok, stderr) = run(repo.path(), &["validate"]);
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("starts with `!`"), "{stderr}");
}

#[test]
fn hash_pattern_refuses_a_leading_bang() {
    let dir = tempfile::tempdir().unwrap();
    let (ok, stderr) = run(dir.path(), &["hash", "--pattern", "!plugins/**"]);
    assert!(!ok, "{stderr}");
    // `--pattern` has no exclude form, so the error doesn't suggest one.
    assert!(stderr.contains("a glob can't leave files out"), "{stderr}");
    assert!(!stderr.contains("exclude: ["), "{stderr}");
}

/// A `!` that isn't first is an ordinary character, and an anchored `/!x` names a root file
/// whose name starts with `!`: both still match, and a change to the file reruns the job.
#[test]
fn a_bang_inside_a_pattern_still_matches_its_file() {
    for (inputs, file) in [
        ("['docs/!notes.md']", "docs/!notes.md"),
        ("['/!x.md']", "!x.md"),
    ] {
        let repo = FixtureRepo::new();
        let steps = "        steps:\n          - run: make check\n";
        repo.write(
            "cigen.yml",
            &format!("{JOB}        inputs: {inputs}\n{steps}"),
        )
        .write(file, "one\n");
        repo.commit("tree");
        let hash = || {
            let output = support::cigen()
                .args(["hash", "--job", "check"])
                .current_dir(repo.path())
                .output()
                .unwrap();
            assert!(output.status.success(), "{inputs}: {output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let before = hash();
        repo.write(file, "two\n");
        repo.commit("change");
        assert_ne!(before, hash(), "{inputs}");
    }
}

/// Modules build their inputs from a path the config gives (letters, digits and `._+-/` only)
/// and from the repository's files. A path gem whose folder starts with `!` would become such a
/// pattern, so the ruby module refuses it.
#[test]
fn a_module_never_contributes_a_leading_bang() {
    let repo = support::ruby::files("github", "ubuntu-latest", ": { cache: false }");
    repo.write(
        "Gemfile.lock",
        "PATH\n  remote: !engine\n  specs:\n    engine (0.1.0)\n\nGEM\n  specs:\n    rake (13.2.1)\n",
    )
    .write("!engine/engine.gemspec", "Gem::Specification.new\n");
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("would read as a pattern"), "{error}");

    let repo = support::ruby::files("github", "ubuntu-latest", ": { path: '!app' }");
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("can only contain"), "{error}");
}
