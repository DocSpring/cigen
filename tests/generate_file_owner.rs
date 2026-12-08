//! Two configs that generate a workflow with the same name into one directory (#453): the
//! second would overwrite the first's file, and the first config's jobs would silently stop
//! running. `generate` reads the existing file's `Source:` header and refuses, naming both.

mod support;

use std::process::Output;
use support::fixture_repo::FixtureRepo;

const JOB: &str = "image: ubuntu-latest\nsteps:\n  - run: echo ok\n";

/// A repository whose root `.cigen` and `app/.cigen` each have a workflow `ci`, with the
/// root's generated.
fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    for dir in ["", "app/"] {
        repo.write(&format!("{dir}.cigen/config.yml"), "provider: github\n")
            .write(&format!("{dir}.cigen/workflows/ci/jobs/test.yml"), JOB);
    }
    repo.generate();
    repo
}

fn generate(repo: &FixtureRepo, config: &str, extra: &[&str]) -> Output {
    support::cigen()
        .args(["generate", "--config", config, "--output", "."])
        .args(extra)
        .current_dir(repo.path())
        .output()
        .unwrap()
}

fn ci(repo: &FixtureRepo) -> String {
    std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap()
}

#[test]
fn a_second_config_with_the_same_workflow_is_refused() {
    let repo = repo();
    let before = ci(&repo);
    for extra in [&[][..], &["--check"]] {
        let output = generate(&repo, "app/.cigen", extra);
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{extra:?}: {said}");
        assert!(
            said.contains(
                "`.github/workflows/ci.yml` was generated from `.cigen`, and `app/.cigen` would \
                 overwrite it"
            ) && said.contains("Rename the workflow in one of `.cigen` and `app/.cigen`"),
            "{extra:?}: {said}"
        );
    }
    assert_eq!(ci(&repo), before);
    let output = generate(&repo, "app/.cigen", &["--format", "json"]);
    let json = String::from_utf8_lossy(&output.stdout);
    assert!(json.contains("\"generated_file_owned\""), "{json}");
    // The config that wrote it regenerates over its own file.
    let output = generate(&repo, ".cigen", &[]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(ci(&repo), before);
}

/// A file whose config is gone (moved or renamed) is nobody's: the config's new place
/// regenerates over it.
#[test]
fn a_file_whose_config_moved_is_taken_back() {
    let repo = repo();
    std::fs::remove_dir_all(repo.path().join(".cigen")).unwrap();
    let output = generate(&repo, "app/.cigen", &[]);
    assert!(output.status.success(), "{output:?}");
    assert!(
        ci(&repo).contains("# Source: app/.cigen\n"),
        "{}",
        ci(&repo)
    );
}

/// A workflow without cigen's header is the project's own, and stays as it always has.
#[test]
fn a_file_without_a_header_is_not_claimed() {
    let repo = repo();
    std::fs::write(
        repo.path().join(".github/workflows/ci.yml"),
        "name: mine\non: push\n",
    )
    .unwrap();
    let output = generate(&repo, "app/.cigen", &[]);
    assert!(output.status.success(), "{output:?}");
}
