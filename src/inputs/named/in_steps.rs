//! What the steps of a job and of the commands it uses name, each unhashable thing with the
//! step it's in, so the job's policy (`crate::inputs::trust`) decides what becomes of it.

use super::Named;
use crate::inputs::trust;
use crate::schema::{CigenConfig, Job};
use anyhow::Result;
use std::collections::BTreeSet;
use std::path::Path;

/// What the steps of `job` and of the `commands` it uses name: files, actions, images. With
/// it, each thing that makes the job unhashable, from the step that holds it.
pub(in crate::inputs) fn in_steps<'a>(
    config: &CigenConfig,
    job_id: &str,
    job: &Job,
    commands: &BTreeSet<String>,
    project_root: &'a Path,
    submodules: Vec<String>,
) -> Result<(Named<'a>, Vec<(trust::Origin, String)>)> {
    let job_at = trust::Policy::of(config, job_id, job).job_at;
    let mut steps = Vec::new();
    // A matrix instance's step takes its origin from the step as written (`steps::Walk`).
    let written = trust::written_steps(config, job_id, job);
    for (index, step) in job.steps.iter().enumerate() {
        let value = serde_json::to_value(step)?;
        let as_written = written.get(index).unwrap_or(&value).clone();
        let index = (job.step_sources.get(index)).map_or(index, |(written, _)| *written);
        steps.push((
            trust::step_origin(&trust::Owner::Job(&job_at), index, &as_written),
            value,
        ));
    }
    for name in commands {
        for (index, step) in config.commands[name].steps.iter().enumerate() {
            let mut value = serde_json::to_value(step)?;
            let origin = trust::step_origin(&trust::Owner::Command(name), index, &value);
            crate::inputs::steps::command_step_sections(config, job, commands, name, &mut value)?;
            steps.push((origin, value));
        }
    }
    let mut named = Named::new(project_root, submodules);
    named.checkout = crate::inputs::checkout_path::checkout_dir(job);
    let mut refused = Vec::new();
    for (origin, value) in steps {
        let before = named.unhashable.len();
        named.steps(&serde_json::Value::Array(vec![value]))?;
        for why in named.unhashable.drain(before..) {
            refused.push((origin.clone(), why));
        }
    }
    Ok((named, refused))
}
