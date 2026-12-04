//! Which generated jobs get a skip flow (`cigen::skip_flow`): a GitHub job with `inputs` does;
//! the `cigen_install` job and every instance of a cigen `matrix:` job don't. A matrix instance's
//! hash step would run `cigen hash --job test-stable`, which fails (STATUS known problem 16), so
//! it runs on every commit instead.

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github
cigen_install:
  job: build_cigen
workflows:
  ci:
    jobs:
      build_cigen:
        image: rust:latest
        inputs: ['src/**']
        steps:
          - run: cargo build --release
      test:
        image: rust:latest
        inputs: ['src/**']
        matrix:
          rust: [stable, beta]
        steps:
          - run: cargo test
      lint:
        image: rust:latest
        inputs: ['src/**']
        steps:
          - run: cargo clippy
";

fn has_hash_step(workflow: &Value, job: &str) -> bool {
    workflow["jobs"][job]["steps"]
        .as_sequence()
        .unwrap_or_else(|| panic!("job `{job}` has steps"))
        .iter()
        .any(|step| step["name"].as_str() == Some("Compute source hash"))
}

#[test]
fn only_jobs_cigen_can_hash_get_a_skip_flow() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/lib.rs", "v1");
    support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .assert()
        .success();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();

    assert!(has_hash_step(&workflow, "lint"), "lint has inputs");
    assert!(
        !has_hash_step(&workflow, "build_cigen"),
        "the install job builds cigen, so it can't use it first"
    );
    for instance in ["test-stable", "test-beta"] {
        assert!(
            !has_hash_step(&workflow, instance),
            "`{instance}` is a matrix instance `cigen hash` doesn't know"
        );
    }
}
