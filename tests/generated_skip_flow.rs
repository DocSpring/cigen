//! Which generated jobs get a skip flow (`cigen::skip_flow`): a GitHub job with `inputs` does,
//! and so does each instance of a cigen `matrix:` job, whose hash step passes its entry; the
//! `cigen_install` job doesn't.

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
        .any(|step| {
            step["name"].as_str() == Some("Compute source hash")
                || step["uses"].as_str() == Some("./.github/cigen/skip-start")
        })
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
    for (instance, entry) in [
        ("test-stable", r#"{"rust":"stable"}"#),
        ("test-beta", r#"{"rust":"beta"}"#),
    ] {
        assert!(
            has_hash_step(&workflow, instance),
            "`{instance}` has inputs"
        );
        let step = support::skip_actions::hash_step(repo.path(), &workflow, instance);
        let args = step["env"]["CIGEN_HASH_ARGS"].as_str().unwrap();
        assert!(args.starts_with("--job test "), "{args}");
        assert!(args.contains("--matrix \"$CIGEN_MATRIX\""), "{args}");
        assert_eq!(step["env"]["CIGEN_MATRIX"].as_str(), Some(entry));
    }
}

/// The install job is found by its config id, never by the name a job is generated as: with a
/// default stage prefix the install job is `default_build_cigen`, and an instance of `fetch` (no
/// inputs) whose id is `build_cigen` still makes the job that needs it run.
#[test]
fn an_instance_named_like_the_install_job_still_stops_a_skip() {
    let config = "provider: github
cigen_install:
  job: build_cigen
workflows:
  ci:
    stage_prefix: true
    default_stage_prefix: true
    jobs:
      build_cigen:
        image: rust:latest
        inputs: ['src/**']
        steps:
          - run: cargo build --release
      fetch:
        image: rust:latest
        matrix:
          stage: [deploy]
          job_name: [build_cigen]
        steps:
          - run: make fetch
      test:
        image: rust:latest
        needs: [fetch]
        inputs: ['src/**']
        steps:
          - run: cargo test
";
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config).write("src/lib.rs", "v1");
    support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .assert()
        .success();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let names: Vec<&str> = workflow["jobs"]
        .as_mapping()
        .unwrap()
        .keys()
        .filter_map(Value::as_str)
        .collect();
    // `fetch`'s instance is keyed `build_cigen` in the expanded config, and generated as
    // `deploy_build_cigen`; the install job is `default_build_cigen`.
    assert!(names.contains(&"deploy_build_cigen"), "{names:?}");
    assert!(names.contains(&"default_build_cigen"), "{names:?}");
    assert!(!has_hash_step(&workflow, "default_test"), "{text}");
}

/// Generates `config` with `provider` and returns the job `job`'s definition as YAML text.
fn generated_job(provider: &str, config: &str, job: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &format!("provider: {provider}\n{config}"))
        .write("src/lib.rs", "v1")
        .write("after/a", "v1");
    support::cigen()
        .args(["generate", "--config", "cigen.yml"])
        .current_dir(repo.path())
        .assert()
        .success();
    let path = match provider {
        "github" => ".github/workflows/ci.yml",
        _ => ".circleci/main.yml",
    };
    let text = std::fs::read_to_string(repo.path().join(path)).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let definition = &workflow["jobs"][job];
    assert!(!definition.is_null(), "no job `{job}`:\n{text}");
    serde_yaml::to_string(definition).unwrap()
}

const AFTER_MATRIX: &str = "workflows:
  ci:
    jobs:
      test:
        image: IMAGE
        inputs: ['src/**']
        matrix:
          rust: [stable, beta]
        steps:
          - run: cargo test
      after:
        image: IMAGE
        needs: [test]
        inputs: ['after/**']
        steps:
          - run: make after
";

#[test]
fn a_job_that_needs_a_matrix_job_keeps_its_skip_flow() {
    // The providers get the config with one job per instance, while `after` still names the
    // matrix job by its config id: each of its instances has a skip flow, so `after` has one too.
    let github = generated_job(
        "github",
        &AFTER_MATRIX.replace("IMAGE", "rust:latest"),
        "after",
    );
    assert!(
        github.contains("uses: ./.github/cigen/skip-start"),
        "{github}"
    );
    let circleci = generated_job(
        "circleci",
        &AFTER_MATRIX.replace("IMAGE", "cimg/base:current"),
        "after",
    );
    assert!(circleci.contains("cigen hash"), "{circleci}");
}
