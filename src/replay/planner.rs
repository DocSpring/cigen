//! Under `skip: planner`, the planner decides for the whole workflow: a job that passed before
//! still runs when a job that needs it runs, since a skipped job leaves no outputs or artifacts
//! behind. Replay reads the workflow as `cigen plan` does
//! ([`crate::planning::local::plan_workflow`]), and turns each planned job's skip into a run when
//! a job that needs it runs, or one the planner leaves out (which always runs, as far as the
//! planner can tell). A job replay leaves out of its counts for its `if:` is planned all the same
//! (the planner reads only the status functions in a job's `if:`), and since replay takes it as
//! never running, it runs what it needs on every push. A job in a running job's `after` isn't run
//! by it (the plan's `runs_if` leaves `after` edges out): the report says it skipped while that
//! job ran. Nor is a producer whose `artifacts:` a running job restores from its pass
//! (`planning::restored`, the edges GitHub's planner gets as `--restores`): it skips while that
//! job runs, and the report says so. Under `skip: in_job` each job checks its own pass, so
//! nothing changes.

use super::commit::Pending;
use super::model::Outcome;
use crate::planning::local::{Verdict, github_workflows, plan_workflow};
use crate::schema::{CigenConfig, SkipMode};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What the planner's rule changed at one commit, by run name.
#[derive(Default)]
pub(super) struct Closure {
    /// Runs that passed but ran, because these running jobs need them
    pub ran_for: BTreeMap<String, BTreeSet<String>>,
    /// Runs that skipped while these jobs, which have them in their `after`, ran
    pub skipped_while: BTreeMap<String, BTreeSet<String>>,
    /// Runs that skipped while these jobs, which restore their `artifacts:`, ran
    pub restored_while: BTreeMap<String, BTreeSet<String>>,
}

/// Applies the planner's rule to one commit's runs, by name, and says what it changed. A config with a `skip: planner`
/// workflow the planner can't read gives the error, and the caller counts every run as ran:
/// generating it would fail too. A config without one is left as it is.
pub(super) fn run_needs(
    config: &CigenConfig,
    root: &Path,
    runs: &mut [Pending],
    closure: &mut Closure,
) -> Result<(), String> {
    let planned = |name: &str| {
        config
            .workflows
            .get(name)
            .is_some_and(|workflow| workflow.skip_mode() == SkipMode::Planner)
    };
    if !config.workflows.keys().any(|name| planned(name)) {
        return Ok(());
    }
    let workflows =
        github_workflows(config, "cigen.yml", root).map_err(|error| format!("{error:#}"))?;
    let ran: BTreeSet<&str> = runs
        .iter()
        .filter(|run| !matches!(run.outcome, Ok(Outcome::Skipped)))
        .map(|run| run.name.as_str())
        .collect();
    let mut runs_now: BTreeSet<String> = BTreeSet::new();
    let mut unread: Option<String> = None;
    for (name, jobs) in &workflows {
        let plan = match plan_workflow(
            name,
            jobs,
            config.cigen_install.job(),
            &BTreeMap::new(),
            false,
        ) {
            Ok(plan) => plan,
            Err(error) => {
                // The other workflows still get the planner's rule. A workflow without a planner
                // needs none.
                if planned(name) {
                    unread.get_or_insert_with(|| format!("workflow `{name}`: {error:#}"));
                }
                continue;
            }
        };
        if !plan.planner {
            continue;
        }
        // Replay names a job by its config id (`build/b`, `pre/setup`) and an instance of a
        // cigen `matrix:` job by its generated name; the plan names each by its generated name.
        let replay_name: BTreeMap<&str, &str> = plan
            .jobs
            .iter()
            .map(|job| {
                let name = if job.matrix.is_some() {
                    &job.id
                } else {
                    &job.config_id
                };
                (job.id.as_str(), name.as_str())
            })
            .collect();
        let name_of = |id: &str| replay_name.get(id).copied().unwrap_or(id).to_string();
        // The jobs that run: those the planner leaves out, and planned jobs that missed.
        let mut running: BTreeSet<&str> = plan
            .jobs
            .iter()
            .filter(|job| {
                job.verdict == Verdict::Runs
                    || (job.verdict == Verdict::LooksUp && ran.contains(name_of(&job.id).as_str()))
            })
            .map(|job| job.id.as_str())
            .collect();
        // A planned job that a job the planner leaves out needs runs whatever its pass.
        runs_now.extend(
            plan.jobs
                .iter()
                .filter(|job| job.planned && job.verdict == Verdict::Runs)
                .map(|job| name_of(&job.id)),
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
                runs_now.insert(name_of(id));
            }
        }
        for job in plan
            .jobs
            .iter()
            .filter(|job| job.verdict == Verdict::LooksUp)
        {
            let name = name_of(&job.id);
            closure.ran_for.entry(name).or_default().extend(
                job.runs_if
                    .iter()
                    .filter(|dependent| running.contains(dependent.as_str()))
                    .map(|dependent| name_of(dependent)),
            );
        }
        // The edges the plan reads as restored (`planning::restored`), for the report.
        let planned_ids: BTreeSet<&str> = plan
            .jobs
            .iter()
            .filter(|job| job.planned)
            .map(|job| job.id.as_str())
            .collect();
        let install = crate::planning::install_job(jobs, config.cigen_install.job())
            .ok()
            .flatten();
        let restored =
            crate::planning::restored::edges(jobs, install, &|id| planned_ids.contains(id));
        for (dependent, producer) in &restored {
            if running.contains(dependent.as_str()) && !running.contains(producer.as_str()) {
                closure
                    .restored_while
                    .entry(name_of(producer))
                    .or_default()
                    .insert(name_of(dependent));
            }
        }
        for dependent in jobs.iter().filter(|job| running.contains(job.id.as_str())) {
            for after in dependent
                .after
                .iter()
                .filter(|after| !running.contains(after.as_str()))
            {
                closure
                    .skipped_while
                    .entry(name_of(after))
                    .or_default()
                    .insert(name_of(&dependent.id));
            }
        }
    }
    // Only a pass the rule turned into a run ran for anyone. (A job in an `after` is recorded only
    // when nothing runs it.)
    let mut forced = BTreeSet::new();
    for run in runs.iter_mut() {
        if runs_now.contains(&run.name) && run.outcome == Ok(Outcome::Skipped) {
            run.outcome = Ok(Outcome::Ran);
            forced.insert(run.name.clone());
        }
    }
    closure.ran_for.retain(|name, _| forced.contains(name));
    unread.map_or(Ok(()), Err)
}
