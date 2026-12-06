//! `cigen generate` warns once for each job without `inputs` that jobs with `inputs` need: it
//! runs on every commit, so they always run too, and nothing else would say why nothing skips.

use crate::support;

use tempfile::tempdir;

/// `package` has no inputs; `test` (a cigen matrix of three) and `lint` need it, `docs` needs
/// nothing.
const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      package:
        image: rust:latest
        steps:
          - run: make package
      test:
        image: rust:latest
        needs: [package]
        inputs: ['src/**']
        matrix:
          python: ['3.11', '3.12', '3.13']
        steps:
          - run: make test
      lint:
        image: rust:latest
        needs: [test]
        inputs: ['src/**']
        steps:
          - run: make lint
      docs:
        image: rust:latest
        inputs: ['docs/**']
        steps:
          - run: make docs
";

fn generate(args: &[&str]) -> (String, String) {
    generate_config(CONFIG, args)
}

fn generate_config(config: &str, args: &[&str]) -> (String, String) {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("cigen.yml"), config).unwrap();
    let output = support::cigen()
        .current_dir(dir.path())
        .arg("generate")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn a_job_without_inputs_that_others_need_warns_once() {
    let (_, stderr) = generate(&[]);
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("has no inputs"))
        .collect();
    assert_eq!(warnings.len(), 1, "{stderr}");
    // Three instances of `test` and `lint`, through `test`.
    assert!(
        warnings[0].contains("job `package` has no inputs")
            && warnings[0].contains("the 4 jobs that need it")
            && warnings[0].contains("give it `inputs`"),
        "{stderr}"
    );
}

#[test]
fn the_warning_has_a_stable_code_in_json() {
    let (stdout, _) = generate(&["--format", "json"]);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let warnings = json["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{json}");
    assert_eq!(warnings[0]["code"], "no_inputs_need");
}

/// A CircleCI approval job has no inputs but hands nothing on, so it isn't named; the job
/// without inputs before it is.
#[test]
fn an_approval_job_isnt_named_but_the_job_before_it_is() {
    let config = "provider: circleci
workflows:
  ci:
    jobs:
      package:
        image: rust:latest
        steps:
          - run: make package
      hold:
        image: rust:latest
        needs: [package]
        circleci:
          type: approval
      deploy:
        image: rust:latest
        needs: [hold]
        inputs: ['src/**']
        steps:
          - run: make deploy
";
    let (_, stderr) = generate_config(config, &[]);
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("has no inputs"))
        .collect();
    assert_eq!(warnings.len(), 1, "{stderr}");
    assert!(
        warnings[0].contains("job `package` has no inputs")
            && warnings[0].contains("the job that needs it"),
        "{stderr}"
    );
}

/// A job that calls a reusable workflow can't have `inputs`, so it isn't named.
#[test]
fn a_reusable_workflow_caller_isnt_named() {
    let config = "provider: github
workflows:
  ci:
    jobs:
      release:
        github:
          uses: ./.github/workflows/release.yml
      notify:
        image: rust:latest
        needs: [release]
        inputs: ['src/**']
        steps:
          - run: make notify
";
    let (_, stderr) = generate_config(config, &[]);
    assert!(!stderr.contains("has no inputs"), "{stderr}");
}
