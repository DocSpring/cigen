//! `--pipeline-value NAME=VALUE` and `--uses-pipeline-value JOB=NAME` on `cigen hash` and
//! `cigen plan`: each pipeline value a job uses goes into that job's own digest, so the job's
//! hash changes with the value, and so does every job that needs it, through the needed job's
//! digest. `cigen plan` gives each job the hash `cigen hash` gives it with the same values; a
//! value a job uses that wasn't given makes it (and every job that needs it) unhashable, so it
//! runs.

use crate::support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = r#"provider: circleci
workflows:
  ci:
    jobs:
      build:
        inputs: ["src/**"]
        steps: [{ run: make }]
      test:
        needs: build
        inputs: ["tests/**"]
        steps: [{ run: make test }]
      lint:
        inputs: ["src/**"]
        steps: [{ run: make lint }]
      mx:
        matrix:
          os: [linux, mac]
        inputs: ["src/**"]
        steps: [{ run: make }]
      after_mx:
        needs: mx
        inputs: ["tests/**"]
        steps: [{ run: make test }]
"#;

const SUITE: &str = "pipeline.parameters.suite";

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "one\n")
        .write("tests/a.rs", "a\n");
    repo.commit("initial");
    repo
}

fn run(repo: &Path, args: &[&str]) -> std::process::Output {
    support::cigen()
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap()
}

/// `cigen hash --job <job>` with `args` after it.
fn hash(repo: &Path, job: &str, args: &[&str]) -> String {
    let mut all = vec!["hash", "--job", job];
    all.extend_from_slice(args);
    let output = run(repo, &all);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn value(name: &str, value: &str) -> String {
    format!("{name}={value}")
}

fn uses(job: &str, name: &str) -> String {
    format!("{job}={name}")
}

/// `--pipeline-value suite=<suite>` and `build` using it.
fn build_with(suite: &str) -> Vec<String> {
    vec![
        "--pipeline-value".into(),
        value(SUITE, suite),
        "--uses-pipeline-value".into(),
        uses("build", SUITE),
    ]
}

fn strs(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

#[test]
fn a_value_a_job_uses_changes_its_hash_and_the_same_value_gives_the_same_hash() {
    let repo = repo();
    let path = repo.path();
    let plain = hash(path, "build", &[]);
    let quick = hash(path, "build", &strs(&build_with("quick")));
    let full = hash(path, "build", &strs(&build_with("full")));
    assert_ne!(quick, plain);
    assert_ne!(quick, full);
    assert_eq!(quick, hash(path, "build", &strs(&build_with("quick"))));
    // An empty value is a value, unlike none at all.
    let empty = hash(path, "build", &strs(&build_with("")));
    assert_ne!(empty, plain);
    assert_ne!(empty, quick);
}

#[test]
fn text_with_quotes_newlines_backslashes_and_equals_signs_is_one_value() {
    let repo = repo();
    let path = repo.path();
    let hashes: Vec<String> = [
        "say \"hi\"",
        "two\nlines",
        "two\nlines\n",
        "a\\tb",
        "a=b",
        "<nil>",
    ]
    .iter()
    .map(|suite| hash(path, "build", &strs(&build_with(suite))))
    .collect();
    let unique: std::collections::BTreeSet<_> = hashes.iter().collect();
    assert_eq!(unique.len(), hashes.len(), "{hashes:?}");
}

#[test]
fn a_job_that_needs_one_using_a_value_changes_with_it() {
    let repo = repo();
    let path = repo.path();
    let quick = hash(path, "test", &strs(&build_with("quick")));
    let full = hash(path, "test", &strs(&build_with("full")));
    assert_ne!(quick, full, "test needs build, whose value changed");
    assert_eq!(quick, hash(path, "test", &strs(&build_with("quick"))));
}

#[test]
fn a_job_that_uses_no_value_and_needs_none_that_do_is_unchanged() {
    let repo = repo();
    let path = repo.path();
    assert_eq!(
        hash(path, "lint", &[]),
        hash(path, "lint", &strs(&build_with("full")))
    );
}

#[test]
fn a_value_a_job_uses_that_wasnt_given_is_an_error() {
    let repo = repo();
    let path = repo.path();
    for job in ["build", "test"] {
        let output = run(
            path,
            &[
                "hash",
                "--job",
                job,
                "--uses-pipeline-value",
                &uses("build", SUITE),
            ],
        );
        assert!(!output.status.success(), "{job}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(SUITE) && stderr.contains("--pipeline-value"),
            "{stderr}"
        );
    }
}

#[test]
fn malformed_arguments_are_errors_that_say_the_form() {
    let repo = repo();
    let path = repo.path();
    for (flag, arg) in [
        ("--pipeline-value", "pipeline.parameters.suite"),
        ("--uses-pipeline-value", "build"),
        ("--pipeline-value", "suite=quick"),
        ("--uses-pipeline-value", "build=suite"),
    ] {
        let output = run(path, &["hash", "--job", "build", flag, arg]);
        assert!(!output.status.success(), "{flag} {arg}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(flag), "{stderr}");
    }
}

#[test]
fn plan_writes_the_hashes_cigen_hash_gives_and_a_missing_value_keeps_the_job_and_its_dependents() {
    let repo = repo();
    let path = repo.path();
    let mut args = vec![
        "plan".to_string(),
        "--hash-dir".into(),
        "hashes".into(),
        "--job".into(),
        "build".into(),
        "--job".into(),
        "test".into(),
        "--job".into(),
        "lint".into(),
    ];
    args.extend(build_with("two\nlines"));
    let output = run(path, &strs(&args));
    assert!(output.status.success(), "{output:?}");
    let read = |job: &str| std::fs::read_to_string(path.join("hashes").join(job)).unwrap();
    for job in ["build", "test", "lint"] {
        assert_eq!(
            read(job),
            hash(path, job, &strs(&build_with("two\nlines"))),
            "{job}"
        );
    }

    // No value given for what build uses: build and test can't hash, so both run; lint plans.
    let output = run(
        path,
        &[
            "plan",
            "--hash-dir",
            "missing",
            "--job",
            "build",
            "--job",
            "test",
            "--job",
            "lint",
            "--uses-pipeline-value",
            &uses("build", SUITE),
        ],
    );
    assert!(output.status.success(), "plan fails open: {output:?}");
    let read = |job: &str| std::fs::read_to_string(path.join("missing").join(job)).unwrap();
    assert!(read("build").starts_with("unplanned-"));
    assert!(read("test").starts_with("unplanned-"));
    assert_eq!(read("lint"), hash(path, "lint", &[]));
}

#[test]
fn a_matrix_entry_and_a_value_both_count() {
    let repo = repo();
    let path = repo.path();
    let entry = r#"{"os":"linux"}"#;
    let with_entry = |suite: &str| {
        let mut args = build_with(suite);
        args.extend(["--matrix".to_string(), entry.to_string()]);
        hash(path, "build", &strs(&args))
    };
    assert_ne!(with_entry("quick"), with_entry("full"));
    assert_ne!(
        with_entry("quick"),
        hash(path, "build", &strs(&build_with("quick")))
    );
}

#[test]
fn explain_shows_the_values_a_job_hashed() {
    let repo = repo();
    let path = repo.path();
    let mut args = vec!["explain".to_string(), "build".into()];
    args.extend(build_with("say \"hi\""));
    let output = run(path, &strs(&args));
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("the pipeline value pipeline.parameters.suite = \"say \\\"hi\\\"\""),
        "{text}"
    );
    assert!(
        text.contains(&hash(path, "build", &strs(&build_with("say \"hi\"")))),
        "{text}"
    );
}

/// A use naming no job in the config would hash that job without its value: an instance's
/// name, the name a job runs as, or a typo.
#[test]
fn a_use_naming_no_job_in_the_config_is_an_error() {
    let repo = repo();
    let path = repo.path();
    let cases: [&[&str]; 3] = [
        &[
            "hash",
            "--job",
            "mx",
            "--matrix",
            r#"{"os":"linux"}"#,
            "--pipeline-value",
            "pipeline.a=quick",
            "--uses-pipeline-value",
            "mx-linux=pipeline.a",
        ],
        &[
            "hash",
            "--job",
            "build",
            "--pipeline-value",
            "pipeline.a=quick",
            "--uses-pipeline-value",
            "biuld=pipeline.a",
        ],
        &[
            "explain",
            "build",
            "--pipeline-value",
            "pipeline.a=quick",
            "--uses-pipeline-value",
            "b=pipeline.a",
        ],
    ];
    for args in cases {
        let output = run(path, args);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("names no job in the config"), "{stderr}");
    }

    // `plan` names a job as it runs (`b`) and by config id (`build`): a use by the run name
    // leaves every job unplanned, so they run.
    let output = run(
        path,
        &[
            "plan",
            "--hash-dir",
            "hashes",
            "--job",
            "b:build",
            "--pipeline-value",
            "pipeline.a=quick",
            "--uses-pipeline-value",
            "b=pipeline.a",
        ],
    );
    assert!(output.status.success(), "plan fails open: {output:?}");
    let written = std::fs::read_to_string(path.join("hashes").join("b")).unwrap();
    assert!(written.starts_with("unplanned-"), "{written}");
}

/// A job that needs a cigen `matrix:` job hashes each instance, each with the matrix job's
/// values.
#[test]
fn a_job_that_needs_a_matrix_job_using_a_value_changes_with_it() {
    let repo = repo();
    let path = repo.path();
    let with = |suite: &str| {
        hash(
            path,
            "after_mx",
            &[
                "--pipeline-value",
                &value(SUITE, suite),
                "--uses-pipeline-value",
                &uses("mx", SUITE),
            ],
        )
    };
    assert_ne!(with("quick"), with("full"));
    assert_eq!(with("quick"), with("quick"));
}

/// GitHub Actions has no pipeline values: the GitHub planner's hash step refuses them rather
/// than hashing without them.
#[test]
fn the_github_planner_refuses_pipeline_values() {
    let repo = repo();
    let path = repo.path();
    for args in [
        ["--pipeline-value", "pipeline.a=quick"],
        ["--uses-pipeline-value", "build=pipeline.a"],
    ] {
        let mut all = vec!["plan", "--github-hashes", "--github-job", "b:build"];
        all.extend_from_slice(&args);
        let output = run(path, &all);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("cannot be used with") && stderr.contains(args[0]),
            "{stderr}"
        );
    }
}
