//! `local_clone:` is checked wherever it's set, and for every job it reaches. A job's checkout
//! must end at the commit the run is for, which Verify checks, so a job whose `checkout:` names
//! another `ref` or `repository` can't have one. Nor can a workflow on `pull_request_target`,
//! whose runs build untrusted code as the user that owns the mirror.

use super::code::ErrorCode;
use super::error::ConfigError;
use super::modules::job_path;
use crate::schema::{CigenConfig, LocalCloneSetting, ResolvedLocalClone};

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let mut levels: Vec<(Vec<String>, &LocalCloneSetting)> = Vec::new();
    if let Some(setting) = &config.local_clone {
        levels.push((Vec::new(), setting));
    }
    for (name, workflow) in &config.workflows {
        if let Some(setting) = &workflow.local_clone {
            levels.push((vec!["workflows".into(), name.clone()], setting));
        }
    }
    for (id, job) in &config.jobs {
        if let Some(setting) = &job.local_clone {
            levels.push((job_path(id, job), setting));
        }
        for (placement, form) in &job.placements {
            if let Some(setting) = &form.local_clone {
                let mut at = job_path(id, job);
                at.extend(["placements".into(), placement.clone()]);
                levels.push((at, setting));
            }
        }
    }
    for (mut at, setting) in levels {
        at.push("local_clone".into());
        if let Some((message, fix)) = setting_problem(setting) {
            errors.push(
                ConfigError::new(ErrorCode::InvalidLocalClone, message)
                    .at(&at)
                    .suggest(fix),
            );
        }
    }
    if !errors.is_empty() {
        return errors;
    }
    for (id, job) in &config.jobs {
        let workflow_name = job.workflow.as_deref().unwrap_or("ci");
        let workflow = config.workflows.get(workflow_name);
        let resolved = |own: Option<&LocalCloneSetting>| {
            ResolvedLocalClone::resolve([
                config.local_clone.as_ref(),
                workflow.and_then(|w| w.local_clone.as_ref()),
                own,
            ])
            .is_some()
        };
        // The job as written, or any of its forms, which change only its own setting
        let any_form = (job.placements.values())
            .any(|form| form.local_clone.is_some() && resolved(form.local_clone.as_ref()));
        if !resolved(job.local_clone.as_ref()) && !any_form {
            continue;
        }
        let mut at = job_path(id, job);
        at.push("local_clone".into());
        let moved: Vec<&str> = ["ref", "repository"]
            .into_iter()
            .filter(|key| job.checkout.as_ref().is_some_and(|c| c.contains_key(*key)))
            .collect();
        if let Some(key) = moved.first() {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidLocalClone,
                    format!(
                        "job `{id}` checks out another `{key}`, so its checkout can't be verified \
                         against the run's commit"
                    ),
                )
                .at(&at)
                .suggest("Set `local_clone: false` on the job."),
            );
        }
        if crate::untrusted_checkout::github_triggers(config, workflow_name)
            .iter()
            .any(|event| event == "pull_request_target")
        {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidLocalClone,
                    format!(
                        "job `{id}` runs on `pull_request_target`, whose runs can build untrusted \
                         code as the user that owns the mirror"
                    ),
                )
                .at(&at)
                .suggest("Set `local_clone: false` on the job, or its workflow. Use a local clone only where every job is trusted."),
            );
        }
    }
    errors
}

/// What's wrong with one level's setting, and how to fix it.
fn setting_problem(setting: &LocalCloneSetting) -> Option<(String, &'static str)> {
    let (path, timeout) = match setting {
        LocalCloneSetting::Off(false) => return None,
        LocalCloneSetting::Off(true) => {
            return Some((
                "`local_clone: true` names no folder for the mirrors".into(),
                "Write the folder on the runner (`local_clone: /var/cache/cigen-git`), or `false`.",
            ));
        }
        LocalCloneSetting::Path(path) => (Some(path), None),
        LocalCloneSetting::Each(each) => (each.path.as_ref(), each.timeout),
    };
    if let Some(path) = path
        && !path.starts_with('/')
    {
        return Some((
            format!("`{path}` isn't an absolute path"),
            "Write the folder from `/`, such as `/var/cache/cigen-git`.",
        ));
    }
    if timeout == Some(0) {
        return Some((
            "`timeout: 0` would never wait for the mirror".into(),
            "Write the seconds to wait, such as `300`, or leave `timeout` out.",
        ));
    }
    None
}
