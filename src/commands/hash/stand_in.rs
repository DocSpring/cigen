//! What `cigen explain` says about a job's stand-in (`when_skipped:`, #545).

use anyhow::Result;
use std::path::Path;

/// The job whose steps run in `job_id`'s place when it skips (`when_skipped:`, #545):
/// `cigen_skipped_<job>` under the planner, or the job itself when it checks its own pass.
pub fn stand_in(base_dir: &Path, config: Option<&Path>, job_id: &str) -> Result<Option<String>> {
    let (config, _, _) = super::load(base_dir, config)?;
    let Some(job) = config
        .jobs
        .get(job_id)
        .filter(|job| job.when_skipped.is_some())
    else {
        return Ok(None);
    };
    let workflow = job
        .workflow
        .as_deref()
        .and_then(|name| config.workflows.get(name));
    let mode = job
        .skip
        .unwrap_or(workflow.map(|w| w.skip_mode()).unwrap_or_default());
    Ok(Some(match mode {
        cigen::schema::SkipMode::Planner => {
            format!("{}{job_id}", cigen::planning::STAND_IN_PREFIX)
        }
        cigen::schema::SkipMode::InJob => job_id.to_string(),
    }))
}

/// What `explain` says about the job's stand-in, if it has one.
pub fn stand_in_note(job: &str, stand_in: Option<&str>) -> String {
    match stand_in {
        None => String::new(),
        Some(own) if own == job => "\nWhen it skips, its `when_skipped` steps run in its place, \
             after its skip step.\n"
            .to_string(),
        Some(stand_in) => format!(
            "\nWhen the plan skips it, its `when_skipped` steps run in its place, in the job \
             `{stand_in}`, with its environment and secrets.\n"
        ),
    }
}
