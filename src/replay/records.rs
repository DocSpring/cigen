//! Which runs at one commit record their pass, as the GitHub provider generates them: every run
//! that ran, except a downloader whose producers didn't all run their steps
//! ([`crate::planning::producers::records_when`]): when only a downloader's inputs change, its
//! producer finds its pass, skips its steps and uploads nothing, so the downloader records
//! nothing and runs again on the next push (#280). And a downloader behind a producer it can't
//! read (a GitHub matrix, or one it reaches through another job) never records (known problem
//! 50). Without this, replay would count those downloaders' next runs as skips (#285).

use super::commit::Pending;
use super::model::{Outcome, PassStore};
use crate::planning::local::{github_workflows, plan_workflow};
use crate::planning::producers::records_when;
use crate::schema::{CigenConfig, SkipMode};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Records the pass of each run in `runs` that ran and may record, at `time`.
pub(super) fn record(
    config: &CigenConfig,
    root: &Path,
    runs: &[Pending],
    store: &mut PassStore,
    time: i64,
) {
    let held = held_back(config, root, runs);
    for run in runs {
        let Some(hash) = &run.hash else { continue };
        if run.outcome == Ok(Outcome::Ran) && !held.contains(&run.name) {
            store.record(&run.name, hash, time);
        }
    }
}

/// The runs, by name, that ran but don't record. When cigen can't build a config's GitHub
/// jobs, every run records, as before replay modelled downloaders; a `skip: planner` workflow
/// the planner can't read records nothing (`super::planner` counts its runs as ran).
fn held_back(config: &CigenConfig, root: &Path, runs: &[Pending]) -> BTreeSet<String> {
    let mut held = BTreeSet::new();
    let Ok(workflows) = github_workflows(config, "cigen.yml", root) else {
        return held;
    };
    let ran: BTreeSet<&str> = runs
        .iter()
        .filter(|run| !matches!(run.outcome, Ok(Outcome::Skipped)))
        .map(|run| run.name.as_str())
        .collect();
    let names: BTreeSet<&str> = runs.iter().map(|run| run.name.as_str()).collect();
    for (name, jobs) in &workflows {
        // Replay names an instance of a cigen `matrix:` job by its generated name, and any other
        // job by its config id (`build/b`, `pre/setup`).
        let name_of = |id: &str| -> String {
            let job = jobs.iter().find(|job| job.id == id);
            match job {
                Some(job) if !names.contains(job.id.as_str()) => job.config_id.clone(),
                _ => id.to_string(),
            }
        };
        let planner = config
            .workflows
            .get(name)
            .is_some_and(|workflow| workflow.skip_mode() == SkipMode::Planner);
        let mut planned: BTreeSet<&str> = BTreeSet::new();
        if planner {
            let Ok(plan) = plan_workflow(
                name,
                jobs,
                config.cigen_install.job(),
                &BTreeMap::new(),
                false,
            ) else {
                held.extend(jobs.iter().map(|job| name_of(&job.id)));
                continue;
            };
            planned.extend(
                jobs.iter().map(|job| job.id.as_str()).filter(|id| {
                    plan.planner && plan.jobs.iter().any(|p| p.id == *id && p.planned)
                }),
            );
        }
        let is_planned = |id: &str| planned.contains(id);
        for job in jobs {
            let job_name = name_of(&job.id);
            if !ran.contains(job_name.as_str()) {
                continue;
            }
            let records = records_when(job, jobs, &is_planned).is_some_and(|producers| {
                producers
                    .iter()
                    .all(|producer| ran.contains(name_of(producer).as_str()))
            });
            if !records {
                held.insert(job_name);
            }
        }
    }
    held
}
