//! What `cigen explain` says about a job's stand-in (`when_skipped:`, #545).

use anyhow::{Context, Result};
use std::path::Path;

/// The job whose steps run in `job_id`'s place when it skips (`when_skipped:`, #545):
/// `cigen_skipped_<job>` when the planner plans it, or the job itself when it checks its own pass.
pub fn stand_in(
    base_dir: &Path,
    config_path: Option<&Path>,
    job_id: &str,
) -> Result<Option<String>> {
    let (config, _, _) = super::load(base_dir, config_path)?;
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
    // As the generator decides (#585): a job the planner plans has a stand-in job; any other,
    // such as one whose `runs-on` comes from a job it needs, checks its own pass and runs the
    // stand-in's steps itself.
    let planned = match mode {
        cigen::schema::SkipMode::Planner => planned(base_dir, config_path, job_id)?,
        cigen::schema::SkipMode::InJob => false,
    };
    Ok(Some(if planned {
        format!("{}{job_id}", cigen::planning::STAND_IN_PREFIX)
    } else {
        job_id.to_string()
    }))
}

/// Whether the GitHub planner plans `job_id` (or any of its matrix instances): the jobs and
/// reasons `cigen plan` and the generator use.
fn planned(base_dir: &Path, config: Option<&Path>, job_id: &str) -> Result<bool> {
    let root = super::canonicalize_path(base_dir)?;
    let config_path = match config {
        Some(path) => super::resolve_path(&root, path),
        None => cigen::config::find(base_dir)?,
    };
    let loaded = cigen::config::load_for(&config_path, &root)?;
    let file = config_path
        .file_name()
        .and_then(|name| name.to_str())
        .with_context(|| {
            format!(
                "the config path has no file name: {}",
                config_path.display()
            )
        })?;
    let install = match &loaded.cigen_install {
        cigen::schema::CigenInstall::Job(id) => Some(id.as_str()),
        cigen::schema::CigenInstall::Release => None,
    };
    for jobs in cigen::planning::local::github_workflows(&loaded, file, &root)?.values() {
        let install_job = cigen::planning::install_job(jobs, install)?;
        let reasons = cigen::planning::workflow_planning(jobs, install_job)?.reasons;
        if jobs.iter().any(|job| {
            (job.config_id == job_id || job.id == job_id) && reasons[job.id.as_str()].is_none()
        }) {
            return Ok(true);
        }
    }
    Ok(false)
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
