//! `pass_store: { s3 }`: `skip: planner` workflows keep their passes in an S3-compatible bucket.
//! The planner reads with the repository's read-only key; the gate records with the write key,
//! which lives in an environment (`cigen-pass-write`) that only a push to a trusted branch names,
//! so a pull request's gate never holds it and never names the environment (whose deployment
//! branches would refuse it).

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

const JOBS: &str = r#"workflows:
  ci:
    skip: planner
    jobs:
      build:
        image: rust:latest
        inputs: ["src/**"]
        steps:
          - run: cargo build
      test:
        image: rust:latest
        needs: [build]
        inputs: ["src/**", "tests/**"]
        steps:
          - run: cargo test
"#;

const S3: &str = "pass_store:
  s3:
    bucket: cigen-passes
    region: auto
    endpoint: https://account.r2.cloudflarestorage.com
    prefix: ci/
  generation: 3
";

/// A push to the repository's default branch: the only run that records, by default.
const TRUSTED: &str = "github.event_name == 'push' && github.ref == format('refs/heads/{0}', github.event.repository.default_branch)";

fn repo(top: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &format!("provider: github\n{top}{JOBS}"))
        .write("src/lib.rs", "one\n")
        .write("tests/a.rs", "a\n");
    repo.commit("initial");
    repo
}

fn generate(repo: &FixtureRepo) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .output()
        .unwrap()
}

fn workflow(repo: &FixtureRepo) -> Value {
    let output = generate(repo);
    assert!(output.status.success(), "{output:?}");
    serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap(),
    )
    .unwrap()
}

fn step<'a>(job: &'a Value, starts: &str) -> &'a Value {
    job["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["run"].as_str().is_some_and(|run| run.contains(starts)))
        .unwrap_or_else(|| panic!("no step runs `{starts}`: {job:?}"))
}

fn read_keys(step: &Value) {
    assert_eq!(
        step["env"]["AWS_ACCESS_KEY_ID"],
        Value::from("${{ secrets.CIGEN_S3_ACCESS_KEY_ID }}")
    );
    assert_eq!(
        step["env"]["AWS_SECRET_ACCESS_KEY"],
        Value::from("${{ secrets.CIGEN_S3_SECRET_ACCESS_KEY }}")
    );
}

#[test]
fn the_planner_reads_the_bucket_with_the_repositorys_key_and_no_token() {
    let workflow = workflow(&repo(S3));
    let plan = &workflow["jobs"]["cigen_plan"];
    // No OIDC token: the bucket takes keys.
    assert!(plan["permissions"].get("id-token").is_none(), "{plan:?}");
    assert!(plan.get("environment").is_none(), "{plan:?}");
    let decide = step(plan, "cigen plan --github-decide");
    let script = decide["run"].as_str().unwrap();
    for expected in [
        "--store-url s3://cigen-passes/ci/",
        "--s3-region auto",
        "--s3-repository \"$GITHUB_REPOSITORY_ID\"",
        "--s3-endpoint https://account.r2.cloudflarestorage.com",
        "--generation 3",
        "--hash \"build=$CIGEN_PLANNED_0\"",
    ] {
        assert!(script.contains(expected), "{expected}: {script}");
    }
    read_keys(decide);
}

#[test]
fn only_a_trusted_push_gate_names_the_write_environment_and_records() {
    let workflow = workflow(&repo(S3));
    let gate = &workflow["jobs"]["cigen_gate"];
    assert!(gate["permissions"].get("id-token").is_none(), "{gate:?}");
    // Named only on a trusted push: a pull request's gate names none, so the environment's
    // deployment branches never refuse it, and it never holds the write key.
    assert_eq!(
        gate["environment"]["name"],
        Value::from(format!("${{{{ {TRUSTED} && 'cigen-pass-write' || '' }}}}"))
    );
    assert_eq!(gate["environment"]["deployment"], Value::Bool(false));

    let record = step(gate, "cigen record");
    assert_eq!(
        record["if"],
        Value::from(format!(
            "${{{{ env.ACT != 'true' && needs.cigen_plan.result == 'success' && {TRUSTED} }}}}"
        ))
    );
    assert_eq!(record["continue-on-error"], Value::Bool(true));
    let script = record["run"].as_str().unwrap();
    for expected in [
        "--store-url s3://cigen-passes/ci/",
        "--s3-region auto",
        "--s3-repository \"$GITHUB_REPOSITORY_ID\"",
        "--s3-endpoint https://account.r2.cloudflarestorage.com",
        "--generation 3",
    ] {
        assert!(script.contains(expected), "{expected}: {script}");
    }
    // The environment's keys replace the repository's under the same names.
    read_keys(record);
}

#[test]
fn trusted_branches_and_the_write_environment_can_be_named() {
    let config = S3.replace(
        "  generation: 3\n",
        "    trusted_branches: [main, release/2.x]\n    write_environment: passes-write\n  generation: 3\n",
    );
    let workflow = workflow(&repo(&config));
    let trusted = "github.event_name == 'push' && (github.ref == 'refs/heads/main' || github.ref == 'refs/heads/release/2.x')";
    let gate = &workflow["jobs"]["cigen_gate"];
    assert_eq!(
        gate["environment"]["name"],
        Value::from(format!("${{{{ {trusted} && 'passes-write' || '' }}}}"))
    );
    let record = step(gate, "cigen record");
    assert_eq!(
        record["if"],
        Value::from(format!(
            "${{{{ env.ACT != 'true' && needs.cigen_plan.result == 'success' && {trusted} }}}}"
        ))
    );
    let script = record["run"].as_str().unwrap();
    assert!(script.contains("--trusted-branch main"), "{script}");
    assert!(script.contains("--trusted-branch release/2.x"), "{script}");
}

#[test]
fn an_s3_store_without_an_endpoint_uses_aws_and_without_a_prefix_the_bucket_root() {
    let config = "pass_store:\n  s3:\n    bucket: passes\n    region: eu-west-1\n";
    let workflow = workflow(&repo(config));
    let script = step(
        &workflow["jobs"]["cigen_plan"],
        "cigen plan --github-decide",
    )["run"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(script.contains("--store-url s3://passes/ "), "{script}");
    assert!(script.contains("--s3-region eu-west-1"), "{script}");
    assert!(!script.contains("--s3-endpoint"), "{script}");
    assert!(!script.contains("--generation"), "{script}");
}

#[test]
fn a_bad_s3_store_is_a_config_error_that_says_what_to_change() {
    let s3 = "  s3:\n    bucket: passes\n    region: eu-west-1\n";
    for (top, says) in [
        (
            format!("pass_store:\n  url: https://store.example\n{s3}"),
            "`url` or `s3`",
        ),
        (
            "pass_store:\n  generation: 1\n".to_string(),
            "`url` or `s3`",
        ),
        (
            format!("pass_store:\n{s3}    endpoint: http://s3.example.com\n"),
            "can't carry the bucket's keys",
        ),
        (
            format!("pass_store:\n{s3}    trusted_branches: [\"main'\"]\n"),
            "trusted_branches",
        ),
        (
            format!("pass_store:\n{s3}    trusted_branches: [\"release/*\"]\n"),
            "trusted_branches",
        ),
        (
            format!("pass_store:\n{s3}    trusted_branches: []\n"),
            "trusted_branches",
        ),
        (
            format!("pass_store:\n{s3}    write_environment: null\n"),
            "write_environment",
        ),
        (
            format!("pass_store:\n{s3}    write_environment: \"\"\n"),
            "write_environment",
        ),
        (format!("pass_store:\n{s3}    prefix: /ci\n"), "prefix"),
        (
            format!("pass_store:\n{s3}    prefix: ci\n"),
            "doesn't end with `/`",
        ),
        (
            format!("pass_store:\n{s3}    write_environment: \"o'brien\"\n"),
            "write_environment",
        ),
        (
            "pass_store:\n  s3:\n    bucket: passes\n    region: auto\n".to_string(),
            "needs `endpoint`",
        ),
        (format!("pass_store:\n{s3}    ttl: 30\n"), "ttl"),
    ] {
        let repo = FixtureRepo::new();
        repo.write("cigen.yml", &format!("provider: github\n{top}{JOBS}"));
        let output = generate(&repo);
        assert!(!output.status.success(), "{top}: {output:?}");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains(says), "{top}\nwants {says}: {text}");
    }
}

/// `cigen record` on a bucket writes only on a push to a trusted branch, and says which keys a
/// run that should record is missing.
#[test]
fn record_to_a_bucket_says_why_it_recorded_nothing() {
    let hash = "9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";
    let dir = tempfile::tempdir().unwrap();
    let event = dir.path().join("event.json");
    std::fs::write(&event, r#"{"repository": {"default_branch": "main"}}"#).unwrap();
    let said = |name: &str, git_ref: &str, trusted: &[&str]| {
        let mut command = support::cigen();
        command
            .current_dir(dir.path())
            .env("GITHUB_EVENT_NAME", name)
            .env("GITHUB_REF", git_ref)
            .env("GITHUB_SHA", "abc123")
            .env("GITHUB_EVENT_PATH", &event)
            .env_remove("AWS_ACCESS_KEY_ID")
            .env_remove("AWS_SECRET_ACCESS_KEY")
            .env_remove("ACTIONS_ID_TOKEN_REQUEST_URL")
            .env_remove("GITHUB_STEP_SUMMARY")
            .args([
                "record",
                "--store-url",
                "s3://passes/ci/",
                "--s3-region",
                "auto",
                "--s3-repository",
                "42",
            ])
            .args(["--job", &format!("test={hash}")]);
        for branch in trusted {
            command.args(["--trusted-branch", branch]);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    // The default branch, from the event payload: a trusted push without keys.
    let main = said("push", "refs/heads/main", &[]);
    assert!(main.contains("no bucket keys"), "{main}");
    for (name, git_ref, trusted) in [
        ("push", "refs/heads/feature", &[][..]),
        ("pull_request", "refs/pull/1/merge", &[]),
        ("workflow_dispatch", "refs/heads/main", &[]),
        ("push", "refs/heads/main", &["release"]),
    ] {
        let out = said(name, git_ref, trusted);
        assert!(
            out.contains("isn't a push to a trusted branch"),
            "{name} {git_ref}: {out}"
        );
        assert!(!out.contains("no bucket keys"), "{out}");
    }
}
