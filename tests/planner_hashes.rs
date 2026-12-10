//! Every golden fixture with a planner: the hash `cigen_plan` computes for each planned job is
//! the hash the job computes for itself. Each side runs the exact script cigen generated, in a
//! git repository holding the fixture. A difference would make every planned job miss its pass
//! (and print `cigen hash --expect`'s warning) on every run.

mod support;

use serde_yaml::Value;
use support::planner_steps::{planned_fixture_workflows, repository, run_step, step_script};

#[test]
fn every_planned_jobs_hash_matches_the_planners() {
    let mut checked = 0;
    for (path, fixture_root) in planned_fixture_workflows() {
        let text = std::fs::read_to_string(&path).unwrap();
        let repo = repository(&fixture_root);
        let workflow: Value = serde_yaml::from_str(&text).unwrap();

        let planned = run_step(repo.path(), step_script(&workflow, "cigen_plan", "hashes"));
        assert!(!planned.is_empty(), "{}", path.display());
        for (output, plan_hash) in &planned {
            let Some(job) = output.strip_prefix("hash_") else {
                continue;
            };
            // The Node releases the plan hashed, as the job's `needs.cigen_plan.outputs` give them.
            let (script, mut env) = step_script(&workflow, job, "compute_hash");
            if let Some(releases) = planned.get(&format!("node_releases_{job}")) {
                env.push(("CIGEN_NODE_RELEASES".to_string(), releases.clone()));
            }
            // What the plan's command inputs printed, as `needs.cigen_plan.outputs` give it.
            if let Some(outputs) = planned.get(&format!("command_outputs_{job}")) {
                env.push(("CIGEN_COMMAND_OUTPUTS".to_string(), outputs.clone()));
            }
            // A GitHub matrix is planned under its unit hash, which any entry's step writes.
            let matrix = workflow["jobs"][job]["strategy"].is_mapping();
            if matrix {
                env.push(("CIGEN_MATRIX".to_string(), r#"{"any":"entry"}"#.to_string()));
            }
            let own = run_step(repo.path(), (script, env));
            let hash = if matrix { "unit_hash" } else { "job_hash" };
            assert_eq!(
                own.get(hash),
                Some(plan_hash),
                "{}: job `{job}`",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "no fixture has a planner");
}
