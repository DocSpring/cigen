//! The local `cigen plan` and `cigen replay` count a producer whose `artifacts:` a running job
//! restores as skipping, as the generated planner plans it (`--restores`): `test` restores
//! `build`'s outputs from its pass, so `build` may skip while `test` runs. A change to `build`'s
//! inputs runs both.

mod support;

use serde_json::Value as Json;
use std::collections::BTreeMap;
use support::artifacts::{BUILD, fixture};
use support::fixture_repo::FixtureRepo;
use support::planner_steps::{decide_with_every_hit, run_step, step_script};

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

/// `cigen plan --format json`'s jobs, by id.
fn local_plan(repo: &FixtureRepo) -> BTreeMap<String, Json> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["plan", "--format", "json", "--workflow", "ci"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let plan: Json = serde_json::from_slice(&output.stdout).unwrap();
    plan["workflows"][0]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| (job["id"].as_str().unwrap().to_string(), job.clone()))
        .collect()
}

/// The generated planner's decision for each planned job when `build`'s lookup hits and
/// `test`'s misses.
fn generated_plan(repo: &FixtureRepo) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let hashes = run_step(repo.path(), step_script(&workflow, "cigen_plan", "hashes"));
    let planned = support::planner_steps::planned_hashes(&text, &hashes);
    let (script, mut env) = decide_with_every_hit(&workflow, &planned);
    let decide = workflow["jobs"]["cigen_plan"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["id"] == "decide")
        .unwrap();
    let test_lookup = decide["env"]
        .as_mapping()
        .unwrap()
        .iter()
        .find(|(_, value)| {
            value.as_str()
                == Some(&format!(
                    "${{{{ steps.{}.outputs.cache-hit }}}}",
                    support::planner_steps::plan_output(&text, "lookup", "test")
                ))
        })
        .map(|(name, _)| name.as_str().unwrap().to_string())
        .expect("a lookup for `test`");
    for (name, value) in &mut env {
        if *name == test_lookup {
            value.clear();
        }
    }
    let decided = run_step(repo.path(), (&script, env));
    ["build", "test"]
        .into_iter()
        .map(|id| {
            let plan = support::planner_steps::plan_output(&text, "plan", id);
            (id.to_string(), decided[&plan].clone())
        })
        .collect()
}

#[test]
fn the_local_plan_lets_a_restored_producer_skip_as_the_generated_planner_does() {
    let repo = fixture(BUILD);
    repo.commit("fixture");
    let local = local_plan(&repo);
    let build = &local["build"];
    assert_eq!(build["verdict"], "looks_up", "{build}");
    // `test` doesn't make it run: no `runs_if`.
    assert!(build.get("runs_if").is_none(), "{build}");
    let reason = build["reason"].as_str().unwrap();
    assert!(
        reason.ends_with(
            "; `test` restores its `artifacts:` from its pass, so it can skip while it runs"
        ),
        "{reason}"
    );
    // The generated planner agrees: with `test` running, `build` still skips on its hit.
    let generated = generated_plan(&repo);
    assert_eq!(generated["build"], "skip", "{generated:?}");
    assert_eq!(generated["test"], "run", "{generated:?}");
}

#[test]
fn a_producer_without_artifacts_still_runs_with_the_job_that_needs_it() {
    let repo = fixture(BUILD);
    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    repo.write(
        ".cigen/config.yml",
        &config.replace("        artifacts: [{path: dist}, {path: out}]\n", ""),
    )
    .generate();
    repo.commit("fixture");
    let local = local_plan(&repo);
    assert_eq!(local["build"]["runs_if"], serde_json::json!(["test"]));
    assert_eq!(generated_plan(&repo)["build"], "run");
}

/// The replay of three commits: both run; only `test`'s inputs change; `build`'s inputs change.
fn replay(repo: &FixtureRepo, format: &str) -> String {
    repo.commit_at("c1", START);
    repo.write("tests/more.txt", "1\n");
    repo.commit_at("c2: tests changed", START + DAY);
    repo.write("src/app.txt", "version two\n");
    repo.commit_at("c3: build's input changed", START + 2 * DAY);
    let output = support::cigen()
        .args(["replay", "--last", "3", "--format", format])
        .current_dir(repo.path())
        .output()
        .expect("run cigen replay");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn replay_counts_the_restored_producer_as_skipping_and_runs_it_when_its_inputs_change() {
    let repo = fixture(BUILD);
    let report: Json = serde_json::from_str(&replay(&repo, "json")).unwrap();
    let job = |id: &str| {
        let job = &report["jobs"][id];
        (
            job["ran"].as_u64().unwrap(),
            job["skipped"].as_u64().unwrap(),
        )
    };
    // c1 runs both; c2 runs `test` only, with `build` restored; c3 changes `build`'s input, so
    // both run.
    assert_eq!(job("build"), (2, 1), "{report}");
    assert_eq!(job("test"), (3, 0), "{report}");
    assert_eq!(
        report["jobs"]["build"]["restored_while"],
        serde_json::json!(["test"]),
        "{report}"
    );
    assert!(report["jobs"]["build"].get("ran_for").is_none(), "{report}");
}

#[test]
fn replay_says_why_the_producer_skipped() {
    let repo = fixture(BUILD);
    let text = replay(&repo, "text");
    assert!(
        text.contains("skipped while `test` ran: they restore its `artifacts:` from its pass"),
        "{text}"
    );
}
