//! #536: a job's `github:` block is passed through as written, so a key GitHub doesn't allow on
//! a job (a cigen key in the wrong block, `github: { checkout: ... }`) made GitHub refuse the
//! whole workflow file, and `validate` didn't notice. Such a key is now an error naming the job
//! and the key, saying where a cigen key belongs.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

fn config(github: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
         lint_migrations:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         github: {github}\n        steps:\n          - run: make lint\n"
    )
}

/// `validate --format json`: whether it's valid, and the `unknown_github_job_key` errors.
fn validate(github: &str) -> (bool, Vec<Json>) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(github))
        .write("src/main.rs", "fn main() {}\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    let errors = report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|error| error["code"] == "unknown_github_job_key")
        .cloned()
        .collect();
    (report["valid"] == true, errors)
}

#[test]
fn a_cigen_key_in_the_github_block_is_an_error_saying_to_move_it() {
    let (valid, errors) = validate("{ checkout: { fetch-depth: 0 } }");
    assert!(!valid);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let message = errors[0]["message"].as_str().unwrap();
    assert!(
        message.contains("job `lint_migrations`") && message.contains("`checkout`"),
        "{message}"
    );
    let suggestion = errors[0]["suggestion"].as_str().unwrap();
    assert!(
        suggestion.contains("move it out of `github:`"),
        "{suggestion}"
    );
}

#[test]
fn a_key_github_doesnt_know_is_an_error_listing_the_allowed_keys() {
    let (valid, errors) = validate("{ timeout_minutes: 5, with: { a: 1 } }");
    assert!(!valid);
    let keys: Vec<&str> = errors
        .iter()
        .map(|error| {
            error["path"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()
                .as_str()
                .unwrap()
        })
        .collect();
    assert_eq!(keys, ["timeout_minutes", "with"], "{errors:?}");
    assert!(
        errors[0]["suggestion"]
            .as_str()
            .unwrap()
            .contains("`timeout-minutes`"),
        "{errors:?}"
    );
    // GitHub may add a key before cigen knows it: the fix says where to ask.
    assert!(
        errors[0]["suggestion"]
            .as_str()
            .unwrap()
            .contains("open an issue on cigen"),
        "{errors:?}"
    );
    assert!(
        errors[1]["suggestion"]
            .as_str()
            .unwrap()
            .contains("reusable workflow"),
        "{errors:?}"
    );
}

#[test]
fn every_key_github_allows_on_a_job_passes() {
    let (valid, errors) = validate(
        "{ name: Lint, permissions: { contents: read }, if: \"github.ref == 'refs/heads/main'\", \
         environment: staging, concurrency: lint, outputs: { a: b }, env: { A: b }, \
         defaults: { run: { shell: bash } }, timeout-minutes: 5, continue-on-error: true, \
         cache-mode: read, snapshot: img }",
    );
    assert!(valid, "{errors:?}");
    assert!(errors.is_empty(), "{errors:?}");
}
