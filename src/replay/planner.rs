//! Under `skip: planner`, the planner decides for the whole workflow: a job that passed before
//! still runs when a job that needs it runs, since a skipped job leaves no outputs or artifacts
//! behind. Replay reads the workflow as `cigen plan --local` does
//! ([`crate::planning::local::plan_workflow`]), and turns each planned job's skip into a run when
//! a job that needs it runs, or one the planner leaves out (which always runs, as far as the
//! planner can tell). Under `skip: in_job` each job checks its own pass, so nothing changes.

use super::commit::Pending;
use super::model::Outcome;
use crate::planning::local::{Verdict, github_workflows, plan_workflow};
use crate::schema::CigenConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Applies the planner's rule to one commit's runs, by name. A config the planner can't read
/// leaves them as they are: generating it would fail too.
pub(super) fn run_needs(config: &CigenConfig, root: &Path, runs: &mut [Pending]) {
    let Ok(workflows) = github_workflows(config, "cigen.yml", root) else {
        return;
    };
    let ran: BTreeSet<String> = runs
        .iter()
        .filter(|run| !matches!(run.outcome, Ok(Outcome::Skipped)))
        .map(|run| run.name.clone())
        .collect();
    let mut runs_now: BTreeSet<String> = BTreeSet::new();
    for (name, jobs) in &workflows {
        let Ok(plan) = plan_workflow(
            name,
            jobs,
            config.cigen_install.job(),
            &BTreeMap::new(),
            false,
        ) else {
            continue;
        };
        if !plan.planner {
            continue;
        }
        // The jobs that run: those the planner leaves out, and planned jobs that missed.
        let mut running: BTreeSet<&str> = plan
            .jobs
            .iter()
            .filter(|job| {
                job.verdict == Verdict::Runs
                    || (job.verdict == Verdict::LooksUp && ran.contains(&job.id))
            })
            .map(|job| job.id.as_str())
            .collect();
        // A planned job that a job the planner leaves out needs runs whatever its pass.
        runs_now.extend(
            plan.jobs
                .iter()
                .filter(|job| job.planned && job.verdict == Verdict::Runs)
                .map(|job| job.id.clone()),
        );
        loop {
            let more: Vec<&str> = plan
                .jobs
                .iter()
                .filter(|job| job.verdict == Verdict::LooksUp && !running.contains(job.id.as_str()))
                .filter(|job| job.runs_if.iter().any(|d| running.contains(d.as_str())))
                .map(|job| job.id.as_str())
                .collect();
            if more.is_empty() {
                break;
            }
            for id in more {
                running.insert(id);
                runs_now.insert(id.to_string());
            }
        }
    }
    for run in runs.iter_mut() {
        if runs_now.contains(&run.name) && run.outcome == Ok(Outcome::Skipped) {
            run.outcome = Ok(Outcome::Ran);
        }
    }
}
