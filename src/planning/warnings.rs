//! A workflow under `skip: planner` whose planner plans none of its jobs: it gets no planner, so
//! every job runs every time, and nothing in the generated workflow says why. `cigen generate`
//! and `cigen validate` warn about it, with each job's reason.

use super::local::github_workflows;
use super::{install_job, workflow_planning};
use crate::schema::{CigenConfig, CigenInstall};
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
        let planning = workflow_planning(&jobs, install_job(&jobs, install)?)?;
        if planning.reasons.values().any(Option::is_none) {
            continue;
        }
        let reasons: Vec<String> = planning
            .reasons
            .iter()
            .filter_map(|(id, reason)| Some(format!("\n  - `{id}`: {}", (*reason)?)))
            .collect();
        warnings.push(format!(
            "workflow `{name}` has `skip: planner`, but the planner can plan none of its jobs, so it gets no planner and every job runs every time:{}",
            reasons.concat()
        ));
    }
    Ok(warnings)
}
