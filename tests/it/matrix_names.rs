//! Job names from a `matrix`: `<job>-<values>`, with every character neither provider allows in a
//! job name (GitHub: letters, digits, `-` and `_`; CircleCI: a letter first) replaced by `_`, so
//! `rust: ["1.90"]` gives `test-1_90` on both. Two combinations that would get the same name are
//! an error.

use crate::support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: [github, circleci]\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        matrix:\n          rust: [\"1.90\", stable]\n        steps:\n          - run: cargo test\n      lint:\n        image: rust:latest\n        needs: [test]\n        steps:\n          - run: cargo clippy\n";

fn generate(config: &str) -> Result<FixtureRepo, String> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config);
    let output = support::cigen()
        .args(["generate"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    if output.status.success() {
        Ok(repo)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

fn read(repo: &FixtureRepo, path: &str) -> Value {
    serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(path)).unwrap()).unwrap()
}

fn job_names(jobs: &Value) -> Vec<String> {
    jobs.as_mapping()
        .unwrap()
        .keys()
        .map(|key| key.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn matrix_values_become_job_names_both_providers_accept() {
    let repo = generate(CONFIG).unwrap();

    let github = read(&repo, ".github/workflows/ci.yml");
    assert_eq!(
        job_names(&github["jobs"]),
        ["lint", "test-1_90", "test-stable"]
    );
    assert_eq!(
        github["jobs"]["lint"]["needs"],
        serde_yaml::from_str::<Value>("[test-1_90, test-stable]").unwrap()
    );

    let circleci = read(&repo, ".circleci/main.yml");
    assert_eq!(
        job_names(&circleci["jobs"]),
        ["lint", "test-1_90", "test-stable", "cigen_gate"]
    );
}

#[test]
fn two_combinations_with_the_same_name_are_an_error() {
    let config = CONFIG.replace("[\"1.90\", stable]", "[\"1.90\", \"1_90\"]");
    let error = generate(&config).err().expect("a name collision fails");
    assert!(error.contains("`test-1_90`"), "{error}");
    assert!(error.contains("1.90") && error.contains("1_90"), "{error}");
}

#[test]
fn a_name_that_would_not_start_with_a_letter_is_an_error() {
    let config = CONFIG.replace(
        "        matrix:\n          rust: [\"1.90\", stable]\n",
        "        matrix:\n          - { job_name: \"9lives\", rust: stable }\n",
    );
    let error = generate(&config)
        .err()
        .expect("a name starting with a digit fails");
    assert!(error.contains("9lives"), "{error}");
}

#[test]
fn a_matrix_name_that_matches_an_ordinary_job_is_an_error() {
    let config = CONFIG.replace(
        "      lint:\n",
        "      test-1_90:\n        image: rust:latest\n        steps:\n          - run: echo ordinary\n      lint:\n",
    );
    let error = generate(&config)
        .err()
        .expect("a collision with an ordinary job fails");
    assert!(error.contains("`test-1_90`"), "{error}");
    assert!(error.contains("rust: 1.90"), "{error}");
}
