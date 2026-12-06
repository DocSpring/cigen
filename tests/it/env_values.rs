//! `env` values may be numbers and booleans, as GitHub Actions accepts them
//! (`RUST_BACKTRACE: 1`, `CI: true`), and a value that isn't a scalar is an error naming its key.

use crate::support;

use cigen::config::from_str;

const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        env:
          RUST_BACKTRACE: 1
          CI: true
          RATIO: 1.5
          NAME: plain
        steps:
          - run: cargo test
            env:
              THREADS: 4
";

#[test]
fn numbers_and_booleans_are_env_values() {
    let config = from_str(CONFIG).expect("the config loads");
    let job = &config.jobs["test"];
    let env: Vec<(&str, &str)> = job
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        env,
        [
            ("CI", "true"),
            ("NAME", "plain"),
            ("RATIO", "1.5"),
            ("RUST_BACKTRACE", "1")
        ]
    );
    let step = serde_json::to_value(&job.steps[0]).expect("a step");
    assert_eq!(step["env"]["THREADS"], "4", "{step}");
}

#[test]
fn the_generated_workflow_carries_them() {
    let dir = tempfile::tempdir().expect("a project");
    std::fs::write(dir.path().join("cigen.yml"), CONFIG).expect("write the config");
    let output = support::cigen()
        .arg("generate")
        .current_dir(dir.path())
        .output()
        .expect("run cigen generate");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let workflow =
        std::fs::read_to_string(dir.path().join(".github/workflows/ci.yml")).expect("the workflow");
    for line in ["RUST_BACKTRACE: '1'", "CI: 'true'", "THREADS: '4'"] {
        assert!(workflow.contains(line), "missing `{line}`:\n{workflow}");
    }
}

#[test]
fn a_step_env_value_that_isnt_a_scalar_names_its_key() {
    let config = CONFIG.replace("THREADS: 4", "THREADS: [1, 2]");
    let errors = from_str(&config).expect_err("a step env list").to_string();
    assert!(errors.contains("`env.THREADS` is a list"), "{errors}");
}

#[test]
fn a_value_that_isnt_a_scalar_names_its_key() {
    for (value, kind) in [
        ("[a, b]", "a list"),
        ("{ a: b }", "a mapping"),
        ("", "empty"),
    ] {
        let config = CONFIG.replace("NAME: plain", &format!("NAME: {value}"));
        let errors = from_str(&config)
            .expect_err("an env value that isn't a scalar")
            .to_string();
        assert!(errors.contains("`env.NAME`"), "{value}: {errors}");
        assert!(errors.contains(kind), "{value}: {errors}");
    }
}
