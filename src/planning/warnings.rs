//! A workflow under `skip: planner` whose planner plans none of its jobs: it gets no planner, so
//! every job runs every time, and nothing in the generated workflow says why. `cigen generate`
//! and `cigen validate` warn about it, with each job's reason.

use super::local::github_workflows;
use super::{install_job, workflow_planning};
use crate::schema::{CigenConfig, CigenInstall, RunnerOs};
use anyhow::Result;
use std::path::Path;

/// The warning's stable code, in `--format json` output.
pub const CODE: &str = "nothing_planned";

/// One warning for each GitHub workflow where some job asks to be planned (`skip: planner` and
/// inputs to check) and the planner plans none.
pub fn nothing_planned(
    config: &CigenConfig,
    config_file: &str,
    project_root: &Path,
) -> Result<Vec<String>> {
    if !config.providers.iter().any(|provider| provider == "github") {
        return Ok(Vec::new());
    }
    let install = match &config.cigen_install {
        CigenInstall::Job(id) => Some(id.as_str()),
        CigenInstall::Release => None,
    };
    let mut warnings = Vec::new();
    for (name, jobs) in github_workflows(config, config_file, project_root)? {
        if !jobs
            .iter()
            // Inputs, not `skip_flow`: a checkout that moves the tree turns the skip flow off,
            // and such a job still asked to be planned.
            .any(|job| job.skip_mode == "planner" && !job.source_files.is_empty())
        {
            continue;
        }
        let install_id = install_job(&jobs, install)?;
        let planning = workflow_planning(&jobs, install_id)?;
        if planning.reasons.values().any(Option::is_none) {
            continue;
        }
        let reasons: Vec<String> = planning
            .reasons
            .iter()
            .filter_map(|(id, reason)| {
                let job = jobs.iter().find(|job| &job.id == id)?;
                let reason = super::reason_text((*reason)?, job, &jobs, install_id);
                Some(format!("\n  - `{id}`: {reason}"))
            })
            .collect();
        warnings.push(format!(
            "workflow `{name}` has `skip: planner`, but the planner can plan none of its jobs, so it gets no planner and every job runs every time:{}",
            reasons.concat()
        ));
    }
    Ok(warnings)
}

/// The stable code of [`mixed_os_matrices`]' warnings.
pub const MIXED_OS_CODE: &str = "mixed_os_matrix";

/// One warning for each job under `skip: planner` that runs GitHub's own matrix on more than one
/// OS and that the loader couldn't split (`config::split_matrix`), with its reason. Its runner
/// reads `matrix`, so the planner leaves it out (`matrix::MATRIX_RUNNER`) and every entry gets a
/// runner on each push; as a cigen `matrix:`, each entry is a job the planner plans.
pub fn mixed_os_matrices(
    config: &CigenConfig,
    config_file: &str,
    project_root: &Path,
) -> Result<Vec<String>> {
    if !config.providers.iter().any(|provider| provider == "github") {
        return Ok(Vec::new());
    }
    let mut warnings = Vec::new();
    for (name, jobs) in github_workflows(config, config_file, project_root)? {
        for job in jobs.iter().filter(|job| job.skip_mode == "planner") {
            if !super::runs_github_matrix(job) {
                continue;
            }
            let mut oses: Vec<RunnerOs> = Vec::new();
            for os in super::runner_platforms(job).into_iter().flatten() {
                if !oses.contains(&os.os) {
                    oses.push(os.os);
                }
            }
            if oses.len() < 2 {
                continue;
            }
            let names: Vec<&str> = [RunnerOs::Linux, RunnerOs::MacOs, RunnerOs::Windows]
                .into_iter()
                .filter(|os| oses.contains(os))
                .map(RunnerOs::name)
                .collect();
            let names = match names.split_last() {
                Some((last, [])) => (*last).to_string(),
                Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
                None => String::new(),
            };
            let unsplit = config.unsplit_matrices.get(&job.config_id);
            let why = unsplit
                .map(|unsplit| {
                    format!(
                        " cigen splits such a matrix into a job per entry, but not this one: {}.",
                        unsplit.reason
                    )
                })
                .unwrap_or_default();
            let fix = unsplit.and_then(|unsplit| unsplit.fix.clone()).unwrap_or_else(|| {
                "Write it as a cigen `matrix:` instead, which makes each entry a job the planner can skip on its own.".to_string()
            });
            warnings.push(format!(
                "job `{}` in workflow `{name}` runs GitHub's own matrix on {names}, so its runner reads `matrix`: the planner leaves it out, and every entry gets a runner on each push.{why} {fix}",
                job.id
            ));
        }
    }
    Ok(warnings)
}
