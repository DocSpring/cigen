//! `pass_store:` in the config: `skip: planner` workflows look passes up in, and record them to,
//! an HTTP pass-record store instead of the GitHub Actions cache. Without it, nothing changes
//! (the golden fixtures pin the generated workflows byte for byte); with it, no job's hash
//! changes, since the hash covers what the job does, not where its passes live.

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

const STORE: &str = "pass_store:\n  url: https://store.example/cigen\n  generation: 3\n";

fn repo(top: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &format!("provider: github\n{top}{JOBS}"))
        .write("src/lib.rs", "one\n")
        .write("tests/a.rs", "a\n");
    repo.commit("initial");
    repo
}

fn workflow(repo: &FixtureRepo) -> Value {
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap(),
    )
    .unwrap()
}

fn hash(repo: &FixtureRepo, job: &str) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", job])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn steps(job: &Value) -> Vec<Value> {
    job["steps"].as_sequence().unwrap().clone()
}

fn uses(step: &Value) -> &str {
    step["uses"].as_str().unwrap_or_default()
}

#[test]
fn a_pass_store_changes_no_jobs_hash_and_no_job() {
    let plain = repo("");
    let stored = repo(STORE);
    for job in ["build", "test"] {
        assert_eq!(hash(&plain, job), hash(&stored, job), "{job}");
    }
    let (plain, stored) = (workflow(&plain), workflow(&stored));
    for job in ["build", "test"] {
        assert_eq!(plain["jobs"][job], stored["jobs"][job], "{job}");
    }
}

#[test]
fn without_a_pass_store_the_planner_uses_the_actions_cache() {
    let workflow = workflow(&repo(""));
    let plan = &workflow["jobs"]["cigen_plan"];
    // The default triggers include `merge_group`, so the plan job reads the merge group's run
    // (`actions: read`) beside checking out (`contents: read`), and nothing more.
    let mut wanted = serde_yaml::Mapping::new();
    wanted.insert("contents".into(), "read".into());
    wanted.insert("actions".into(), "read".into());
    assert_eq!(plan["permissions"], Value::Mapping(wanted));
    assert!(
        steps(plan)
            .iter()
            .any(|step| uses(step).starts_with("actions/cache/restore"))
    );
    let gate = &workflow["jobs"]["cigen_gate"];
    assert!(
        steps(gate)
            .iter()
            .any(|step| uses(step).starts_with("actions/cache/save"))
    );
    let text = serde_yaml::to_string(&workflow).unwrap();
    assert!(
        !text.contains("--store-url") && !text.contains("cigen record"),
        "{text}"
    );
}

#[test]
fn with_a_pass_store_the_planner_and_gate_use_it() {
    let workflow = workflow(&repo(STORE));
    let plan = &workflow["jobs"]["cigen_plan"];
    assert_eq!(plan["permissions"]["id-token"], Value::from("write"));
    assert_eq!(plan["permissions"]["contents"], Value::from("read"));
    assert_eq!(plan["permissions"]["actions"], Value::from("read"));
    assert!(steps(plan).iter().all(|step| !uses(step).contains("cache")));
    let decide = steps(plan)
        .into_iter()
        .find(|step| step["id"] == "decide")
        .unwrap();
    let script = decide["run"].as_str().unwrap();
    for expected in [
        "--store-url https://store.example/cigen",
        "--generation 3",
        "--hash \"build=${{ steps.hashes.outputs.hash_build }}\"",
        "--hash \"test=${{ steps.hashes.outputs.hash_test }}\"",
    ] {
        assert!(script.contains(expected), "{expected}: {script}");
    }
    assert!(!script.contains("--hit"), "{script}");

    let gate = &workflow["jobs"]["cigen_gate"];
    assert_eq!(gate["permissions"]["id-token"], Value::from("write"));
    let gate_steps = steps(gate);
    assert!(gate_steps.iter().all(|step| !uses(step).contains("cache")));
    let record = gate_steps
        .iter()
        .find(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.starts_with("cigen record"))
        })
        .unwrap();
    assert_eq!(record["continue-on-error"], Value::Bool(true));
    // The check that fails the gate is last, and doesn't depend on recording.
    let check = gate_steps.last().unwrap();
    assert_eq!(check["name"], Value::from("Check the jobs' results"));
    assert!(
        check["run"].as_str().unwrap().contains("cigen gate-check"),
        "{check:?}"
    );
    assert!(check.get("continue-on-error").is_none());
}

#[test]
fn a_pass_store_needs_https_and_a_planned_workflow() {
    for (top, jobs, says) in [
        (
            "pass_store:\n  url: http://store.example/cigen\n",
            JOBS,
            "can't carry the run's token",
        ),
        (
            STORE,
            &JOBS.replace("    skip: planner\n", "")[..],
            "no workflow uses the pass store",
        ),
        (
            "pass_store:\n  url: https://store.example\n  ttl: 3\n",
            JOBS,
            "ttl",
        ),
    ] {
        let repo = FixtureRepo::new();
        repo.write("cigen.yml", &format!("provider: github\n{top}{jobs}"));
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["generate"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{top}: {output:?}");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains(says), "{says}: {text}");
    }
}
