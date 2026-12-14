//! The two local composite actions of the in-job skip flow (`cigen::skip_actions`, #628): the
//! files `cigen generate` writes to `.github/cigen/skip-start/` and `skip-end/`, and the two
//! steps a job carries in place of the six it would inline (`skip.rs`).
//!
//! `skip-start` installs cigen when the job installs a release (after checking `install.sh`'s
//! SHA-256, which the job's hash doesn't cover), runs `cigen hash` with the job's
//! arguments and `--skip-actions` (which checks both files against the digest the workflow
//! passes, and adds it to the hash), restores the job's pass marker, and sets `run` to `false`
//! only on a hit outside a scheduled run: the same rule as the inline steps. `skip-end` records
//! the pass and saves it, under the condition the job's step gives it and only under a trigger
//! that runs its own ref's code (`cigen::github_events`), as the inline record step does.
use cigen::skip_actions::{END, START};
use serde_yaml::{Mapping, Value};

mod files;
pub(crate) use files::{end_file, start_file};

/// The id of a job's `skip-start` step, whose outputs its other steps read.
pub(crate) const START_ID: &str = "cigen";

/// When a job's own steps run: unless `skip-start` found its pass. `!= 'false'`, so a
/// `skip-start` that failed (no output) leaves a `failure()` step to run, as the inline steps'
/// condition does when the hash step fails.
pub(crate) fn runs() -> String {
    format!("steps.{START_ID}.outputs.run != 'false'")
}

/// When a job skipped its steps (its stand-in's steps run then).
pub(crate) fn skipped() -> String {
    format!("steps.{START_ID}.outputs.run == 'false'")
}

/// The job's hash, as the job's later steps read it.
pub(crate) fn job_hash() -> String {
    format!("steps.{START_ID}.outputs.job_hash")
}

/// The release whose `install.sh` the written `skip-start` checks: the one every job that
/// installs a release installs, whether or not this job does (one that takes cigen from the
/// install job's artifact doesn't).
pub(crate) fn file_version<'a>(context: &'a crate::context::Context<'_>) -> Option<&'a str> {
    match &context.install {
        crate::context::Install::Release { version } => Some(version),
        crate::context::Install::Job(_) => None,
    }
}

/// The digest of the two files, which every job's `skip-start` step passes, with `skip-start`
/// written for `file_version` ([`file_version`]).
pub(crate) fn digest(file_version: Option<&str>) -> String {
    cigen::skip_actions::digest(&start_file(file_version), &end_file())
}

/// A job's `skip-start` step. `hash_args` are its `cigen hash` arguments as shell words, `env`
/// the hash step's variables (only `CIGEN_MATRIX` and `CIGEN_RUNS_ON_<index>` can be there), and
/// `version` the release it installs, if it installs one, and `file_version` the one `skip-start`
/// is written for ([`file_version`]).
pub(crate) fn start_step(
    job_id: &str,
    hash_args: &str,
    env: &Mapping,
    version: Option<&str>,
    file_version: Option<&str>,
) -> Mapping {
    let mut with = Mapping::new();
    with.insert("job".into(), Value::String(job_id.into()));
    with.insert("digest".into(), Value::String(digest(file_version)));
    with.insert("hash-args".into(), Value::String(hash_args.into()));
    if let Some(version) = version {
        with.insert("cigen-version".into(), Value::String(version.into()));
    }
    // The stated runners go in the step's `env:` under the inline step's names, never into one
    // input: `toJSON` writes an array or object over several lines, so a value can't be told
    // from the next in a joined list, and the hash gets the value the inline step gave it.
    let mut runs_on = Mapping::new();
    for (name, value) in env {
        let (Some(name), Some(value)) = (name.as_str(), value.as_str()) else {
            continue;
        };
        if name == "CIGEN_MATRIX" {
            with.insert("matrix".into(), Value::String(value.into()));
        } else if name.starts_with("CIGEN_RUNS_ON_") {
            runs_on.insert(name.into(), Value::String(value.into()));
        } else {
            unreachable!("an in-job hash step has no `{name}`");
        }
    }
    let mut step = Mapping::new();
    step.insert("id".into(), START_ID.into());
    step.insert("uses".into(), Value::String(format!("./{START}")));
    step.insert("with".into(), Value::Mapping(with));
    if !runs_on.is_empty() {
        step.insert("env".into(), Value::Mapping(runs_on));
    }
    step
}

/// A job's `skip-end` step, under `condition`. `checked`: it records only when its toolchains
/// and action refs are the ones its hash covered.
pub(crate) fn end_step(job_id: &str, condition: String, checked: bool) -> Mapping {
    let mut with = Mapping::new();
    with.insert("job".into(), Value::String(job_id.into()));
    with.insert(
        "hash".into(),
        Value::String(format!("${{{{ {} }}}}", job_hash())),
    );
    with.insert(
        "hit".into(),
        Value::String(format!("${{{{ steps.{START_ID}.outputs.hit }}}}")),
    );
    if checked {
        with.insert("checked".into(), "true".into());
    }
    let mut step = Mapping::new();
    step.insert("if".into(), Value::String(condition));
    step.insert("uses".into(), Value::String(format!("./{END}")));
    step.insert("with".into(), Value::Mapping(with));
    step
}

/// Fails when one of `job`'s own steps has the id `skip-start`'s step takes.
pub(crate) fn check_step_ids(
    job: &cigen::plugin::protocol::JobDefinition,
    steps: &[Mapping],
) -> anyhow::Result<()> {
    let taken = crate::user_steps::flat_steps(steps)
        .any(|step| step.get("id").and_then(Value::as_str) == Some(START_ID));
    if taken {
        anyhow::bail!(
            "job '{}' has a step with the id `{START_ID}`, which cigen gives the step that checks its pass: rename it",
            job.id
        );
    }
    Ok(())
}

/// Points `steps`, a job's, at `skip-start`'s outputs (`read_outputs_from_start`).
pub(crate) fn read_outputs_in(job_id: &str, steps: &mut [Value]) -> anyhow::Result<()> {
    for step in steps {
        read_outputs_from_start(step).map_err(|error| error.context(format!("job '{job_id}'")))?;
    }
    Ok(())
}

/// The hash step's outputs, as `step` reads them, from `skip-start`'s: `job_hash` is one of its
/// own, and the rest (the releases modules install) are in `hash-outputs`, as JSON. Fails on
/// anything else of the hash step's it reads, which `skip-start` doesn't pass on.
pub(crate) fn read_outputs_from_start(step: &mut Value) -> anyhow::Result<()> {
    match step {
        Value::String(text) if text.contains("steps.compute_hash") => {
            let rewritten = text
                .replace("steps.compute_hash.outputs.job_hash", &job_hash())
                .replace(
                    "steps.compute_hash.outputs",
                    &format!("fromJSON(steps.{START_ID}.outputs.hash-outputs)"),
                );
            if rewritten.contains("steps.compute_hash") {
                anyhow::bail!(
                    "a step reads `steps.compute_hash` other than its outputs, which a job that checks its pass with cigen's skip actions doesn't have: {text}"
                );
            }
            *text = rewritten;
        }
        Value::Sequence(items) => {
            for item in items {
                read_outputs_from_start(item)?;
            }
        }
        Value::Mapping(map) => {
            for (_, value) in map.iter_mut() {
                read_outputs_from_start(value)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
#[path = "actions_tests.rs"]
mod tests;
