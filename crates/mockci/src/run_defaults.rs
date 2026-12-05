//! GitHub's `defaults.run` (`shell` and `working-directory`), in a workflow or a job, and where
//! a `run:` step starts because of it.

use crate::workflow::{Job, Step};
use crate::yaml::{check_keys, optional_scalar};
use anyhow::{Result, bail};
use serde_yaml::{Mapping, Value as Yaml};

/// `defaults.run`'s `shell` and `working-directory` in a workflow or a job. Any other key is an
/// error, so a default mockci would ignore can't pass silently.
pub(crate) fn parse(map: &Mapping) -> Result<(Option<String>, Option<String>)> {
    let Some(defaults) = map.get("defaults") else {
        return Ok((None, None));
    };
    let Yaml::Mapping(defaults) = defaults else {
        bail!("`defaults` must be a mapping");
    };
    check_keys(defaults, &["run"], "defaults")?;
    let Some(run) = defaults.get("run") else {
        return Ok((None, None));
    };
    let Yaml::Mapping(run) = run else {
        bail!("`defaults.run` must be a mapping");
    };
    check_keys(run, &["shell", "working-directory"], "defaults.run")?;
    Ok((
        optional_scalar(run, "shell")?,
        optional_scalar(run, "working-directory")?,
    ))
}

/// The directory a step starts in, relative to the workspace: its own `working-directory`, else
/// its job's default (which already fell back to the workflow's).
pub(crate) fn working_directory<'a>(job: &'a Job, step: &'a Step) -> Option<&'a String> {
    step.working_directory
        .as_ref()
        .or(job.working_directory.as_ref())
}
