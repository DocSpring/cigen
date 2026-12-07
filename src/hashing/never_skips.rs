//! Warnings about jobs that can never skip (#389): a job cigen gives no skip flow for a reason
//! the config can change (a step in a directory it can't place, a need that always runs), and a
//! job whose hash holds a value used once (an action that reaches its own directory in a way
//! cigen can't follow), so no pass ever matches it. `validate` lists them, with the reason
//! `cigen explain` gives.

use super::floating::{ReplayChannels, Source, with_source};
use super::{FileHasher, PipelineValues, hash_job};
use crate::schema::CigenConfig;
use crate::skip_flow::{AlwaysRuns, SkipFlows};
use std::path::Path;
use std::rc::Rc;

/// The warnings' code, stable for `--format json`.
pub const CODE: &str = "job_never_skips";

/// Each job of `config`, in job order, that can never skip, with why. A job that never skips
/// by design (no `inputs`, `always_run`, the `cigen_install` job) isn't named.
pub fn warnings(config: &CigenConfig, root: &Path) -> Vec<String> {
    let Some(provider) = config.providers.first() else {
        return Vec::new();
    };
    let flows = SkipFlows::new(config);
    let mut out = Vec::new();
    // Pins resolve to a fixed value: no network, and only what cigen can't hash at all is
    // used once.
    let source = Source::Fixed {
        channels: Rc::new(ReplayChannels::default()),
    };
    with_source(source, || {
        let mut files = FileHasher::new(None);
        for job_id in config.jobs.keys() {
            match flows.of(job_id, provider) {
                Err(reason) if by_design(&reason) => {}
                Err(reason) => out.push(format!("job `{job_id}` never skips: {reason}")),
                Ok(()) => {
                    if let Some(reason) = used_once(config, job_id, root, &mut files) {
                        out.push(format!("job `{job_id}` never skips: {reason}"));
                    }
                }
            }
        }
    });
    out
}

/// A reason the config chose, or that cigen's design gives: nothing to warn about.
fn by_design(reason: &AlwaysRuns) -> bool {
    matches!(
        reason,
        AlwaysRuns::NoInputs
            | AlwaysRuns::Configured
            | AlwaysRuns::InstallBuilder
            | AlwaysRuns::UnsupportedProvider
    )
}

/// The first value used once in the job's hash, as `cigen explain` describes it. A matrix
/// job's entries share their inputs, so its first entry stands for them. A job that doesn't
/// hash is left to the errors that say so.
fn used_once(
    config: &CigenConfig,
    job_id: &str,
    root: &Path,
    files: &mut FileHasher,
) -> Option<String> {
    let entry = match config.jobs.get(job_id)?.matrix {
        Some(_) => crate::orchestrator::job_instances(config, job_id)
            .ok()?
            .first()
            .and_then(|instance| serde_json::to_string(&instance.matrix_values).ok()),
        None => None,
    };
    let pipeline = PipelineValues::default();
    let hashed = hash_job(
        config,
        job_id,
        root,
        files,
        None,
        entry.as_deref(),
        &pipeline,
    )
    .ok()?;
    hashed.used_once.into_iter().next()
}
