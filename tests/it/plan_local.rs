//! `cigen plan` run locally agrees with the planner cigen generates. For every golden fixture
//! with a planner, and for configs with the cases the closure has to get right, it runs the
//! generated `cigen_plan` steps as GitHub would and checks the local plan against them:
//!
//! - the jobs it plans are the hashes step's jobs, with the same hashes;
//! - the jobs it says always run are the decide step's `--always` jobs;
//! - with every lookup a hit, a job the local plan says looks up its key skips, and every other
//!   planned job runs. So a job the local plan says runs never skips in CI.

use crate::support;

use regex::Regex;
use serde_json::Value as Json;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::planner::fixture_with_jobs;
use support::planner_steps::{planned_fixture_workflows, repository, run_step, step_script};

/// `cigen plan --format json --workflow <workflow>`'s jobs, by id.
fn local_plan(repo: &FixtureRepo, workflow: &str) -> BTreeMap<String, Json> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["plan", "--format", "json", "--workflow", workflow])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let plan: Json = serde_json::from_slice(&output.stdout).unwrap();
    let workflows = plan["workflows"].as_array().unwrap();
    assert_eq!(workflows.len(), 1, "{plan}");
    workflows[0]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| (job["id"].as_str().unwrap().to_string(), job.clone()))
        .collect()
}

fn ids<'a>(jobs: impl Iterator<Item = (&'a String, &'a Json)>) -> BTreeSet<String> {
    jobs.map(|(id, _)| id.clone()).collect()
}

/// Checks the local plan of the workflow generated at `workflow_path` against its planner's
/// steps, run in `repo`. Returns the local plan.
fn agrees_with_the_planner(repo: &FixtureRepo, workflow_path: &Path) -> BTreeMap<String, Json> {
    let name = workflow_path.file_stem().unwrap().to_str().unwrap();
    let text = std::fs::read_to_string(workflow_path).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let local = local_plan(repo, name);
    let at = workflow_path.display();

    let hashes = run_step(repo.path(), step_script(&workflow, "cigen_plan", "hashes"));
    // The planner also outputs what some hashes took in (`node_releases_<job>`).
    let planned: BTreeMap<String, String> = hashes
        .iter()
        .filter_map(|(output, hash)| {
            Some((output.strip_prefix("hash_")?.to_string(), hash.clone()))
        })
        .collect();
    let locally_planned = ids(local.iter().filter(|(_, job)| job["planned"] == true));
    assert_eq!(
        locally_planned,
        planned.keys().cloned().collect::<BTreeSet<_>>(),
        "{at}"
    );
    for (id, hash) in &planned {
        assert_eq!(local[id]["hash"], Json::from(hash.as_str()), "{at}: `{id}`");
    }

    let (script, mut env) = step_script(&workflow, "cigen_plan", "decide");
    // A first attempt of a push, not forced: GitHub fills these from expressions.
    for (name, value) in [
        ("CIGEN_RUN_ATTEMPT", "1"),
        ("CIGEN_FORCE", ""),
        ("CIGEN_EVENT", "push"),
    ] {
        env.push((name.to_string(), value.to_string()));
    }
    let always = Regex::new(r"--always '?([A-Za-z0-9_-]+)=").unwrap();
    let ci_always: BTreeSet<String> = always
        .captures_iter(script)
        .map(|captures| captures[1].to_string())
        .collect();
    let local_always = ids(local
        .iter()
        .filter(|(_, job)| job["planned"] == false && job["verdict"] == "runs"));
    assert_eq!(local_always, ci_always, "{at}");

    let lookup =
        Regex::new(r"\$\{\{ steps\.lookup_[A-Za-z0-9_-]+\.outputs\.cache-hit \}\}").unwrap();
    let every_hit = lookup.replace_all(script, "true").into_owned();
    let decided = run_step(repo.path(), (&every_hit, env));
    for id in planned.keys() {
        let ci = decided[&format!("plan_{id}")].as_str();
        let looks_up = local[id]["verdict"] == "looks_up";
        assert_eq!(
            ci == "skip",
            looks_up,
            "{at}: `{id}` is `{ci}` in CI with every lookup a hit, and `{}` locally",
            local[id]["verdict"]
        );
        if looks_up {
            // The key the generated lookup step restores, with this job's hash in it.
            let lookup = workflow["jobs"]["cigen_plan"]["steps"]
                .as_sequence()
                .unwrap()
                .iter()
                .find(|step| step["id"].as_str() == Some(&format!("lookup_{id}")))
                .unwrap_or_else(|| panic!("{at}: no lookup step for `{id}`"));
            let key = lookup["with"]["key"].as_str().unwrap().replace(
                &format!("${{{{ steps.hashes.outputs.hash_{id} }}}}"),
                &planned[id],
            );
            assert_eq!(local[id]["key"], Json::from(key), "{at}: `{id}`");
        }
    }
    local
}

#[test]
fn every_golden_planner_agrees() {
    let workflows = planned_fixture_workflows();
    assert!(!workflows.is_empty(), "no fixture has a planner");
    for (path, root) in workflows {
        agrees_with_the_planner(&repository(&root), &path);
    }
}

fn workflow(repo: &FixtureRepo) -> std::path::PathBuf {
    repo.commit("fixture");
    repo.path().join(".github/workflows/ci.yml")
}

/// A job that always runs (no inputs) needs `test`, which needs `build`: both run, whatever
/// the store holds. `docs` stays a lookup.
#[test]
fn a_job_that_always_runs_runs_what_it_needs() {
    let repo = fixture_with_jobs(
        "",
        "",
        "      notify:\n        image: rust:latest\n        needs: [test]\n        \
         steps:\n          - run: { name: Notify, command: echo done }\n",
    );
    let plan = agrees_with_the_planner(&repo, &workflow(&repo));
    assert_eq!(plan["notify"]["reason"], "it has no inputs to check");
    assert_eq!(plan["test"]["verdict"], "runs");
    assert_eq!(plan["test"]["reason"], "`notify` needs it and runs");
    assert_eq!(plan["build"]["verdict"], "runs");
    assert_eq!(plan["build"]["reason"], "`test` needs it and runs");
    assert_eq!(plan["docs"]["verdict"], "looks_up");
}

/// A job that always runs has `test` in its `after`: `test` and `build` stay lookups, in the
/// local plan and in the generated decide step (`--after`), which agree.
#[test]
fn a_job_in_an_always_running_jobs_after_stays_a_lookup() {
    let repo = fixture_with_jobs(
        "",
        "",
        "      notify:\n        image: rust:latest\n        after: [test]\n        \
         steps:\n          - run: { name: Notify, command: echo done }\n",
    );
    let plan = agrees_with_the_planner(&repo, &workflow(&repo));
    assert_eq!(plan["notify"]["verdict"], "runs");
    assert_eq!(plan["test"]["verdict"], "looks_up", "{}", plan["test"]);
    assert!(plan["test"].get("runs_if").is_none(), "{}", plan["test"]);
    let reason = plan["test"]["reason"].as_str().unwrap();
    assert!(
        reason.ends_with("; it's in the `after` of `notify`, which consumes nothing from it, so it can skip while it runs"),
        "{reason}"
    );
    assert_eq!(plan["build"]["verdict"], "looks_up");
}

/// `build` looks up its key, and runs anyway if `test` (which needs it) runs: never "skips".
#[test]
fn a_planned_job_that_another_needs_runs_if_that_one_does() {
    let repo = fixture_with_jobs("", "", "");
    let plan = agrees_with_the_planner(&repo, &workflow(&repo));
    assert_eq!(plan["build"]["verdict"], "looks_up");
    assert_eq!(plan["build"]["runs_if"], serde_json::json!(["test"]));
    assert_eq!(
        plan["build"]["reason"],
        "runs unless a pass is recorded under its key, and runs anyway if `test` runs (it needs this job)"
    );
    assert!(plan["test"].get("runs_if").is_none(), "{}", plan["test"]);
}

/// A job whose own `if` calls `failure()` decides itself, and doesn't make what it needs run.
#[test]
fn a_job_that_decides_itself_leaves_its_needs_to_the_store() {
    let repo = fixture_with_jobs(
        "",
        "",
        "      alert:\n        image: rust:latest\n        needs: [test]\n        \
         github:\n          if: failure()\n        \
         steps:\n          - run: { name: Alert, command: echo failed }\n",
    );
    let plan = agrees_with_the_planner(&repo, &workflow(&repo));
    assert_eq!(plan["alert"]["verdict"], "decides_itself");
    assert_eq!(plan["alert"]["planned"], false);
    assert_eq!(plan["test"]["verdict"], "looks_up");
}

/// Each instance of a cigen `matrix:` job is planned on its own, with its entry hashed in.
#[test]
fn each_matrix_instance_has_its_own_hash() {
    let repo = fixture_with_jobs(
        "",
        "",
        "      lint:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         matrix:\n          os: [linux, macos]\n        \
         steps:\n          - run: { name: Lint, command: echo lint }\n",
    );
    let plan = agrees_with_the_planner(&repo, &workflow(&repo));
    let lint: Vec<&Json> = plan
        .values()
        .filter(|job| job["config_id"] == "lint")
        .collect();
    assert_eq!(lint.len(), 2, "{plan:?}");
    assert_ne!(lint[0]["hash"], lint[1]["hash"]);
    assert!(lint.iter().all(|job| job["matrix"]["os"].is_string()));
}

/// Changing an input changes the key a job looks up, and every job that needs it.
#[test]
fn changing_an_input_changes_the_key() {
    let repo = fixture_with_jobs("", "", "");
    let before = local_plan(&repo, "ci");
    repo.write("src/build.sh", "echo building again\n");
    let after = local_plan(&repo, "ci");
    assert_ne!(before["build"]["key"], after["build"]["key"]);
    assert_ne!(before["test"]["key"], after["test"]["key"]);
    assert_eq!(before["docs"]["key"], after["docs"]["key"]);
}

#[test]
fn the_text_plan_gives_each_job_a_verdict_and_a_reason() {
    let repo = fixture_with_jobs("", "", "");
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("plan")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.starts_with("Workflow `ci` (planned by `cigen_plan`)\n"),
        "{text}"
    );
    assert!(
        text.contains("  build: looks up cigen/1/0/build/"),
        "{text}"
    );
    assert!(text.contains("(it needs this job)"), "{text}");
    assert!(!text.contains("skips its"), "{text}");
}

fn plan_fails(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("plan")
        .args(args)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn an_unknown_workflow_names_the_workflows() {
    let repo = fixture_with_jobs("", "", "");
    let stderr = plan_fails(&repo, &["--workflow", "nightly"]);
    assert!(
        stderr.contains("no workflow `nightly`: the workflows are `ci`"),
        "{stderr}"
    );
}

#[test]
fn pipeline_values_are_refused() {
    let repo = fixture_with_jobs("", "", "");
    let stderr = plan_fails(&repo, &["--pipeline-value", "a=b"]);
    assert!(stderr.contains("have no pipeline values"), "{stderr}");
}

#[test]
fn a_config_without_github_says_what_to_use() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        \
         steps:\n          - run: { name: Test, command: echo test }\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    let stderr = plan_fails(&repo, &[]);
    assert!(
        stderr.contains("plans GitHub Actions workflows locally"),
        "{stderr}"
    );
    assert!(stderr.contains("cigen explain <job>"), "{stderr}");
}
