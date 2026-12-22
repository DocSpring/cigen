//! Warnings about jobs that can never skip (#389): a job cigen gives no skip flow for a reason
//! the config can change (a step in a directory it can't place, a need that always runs), and a
//! job whose hash holds a value used once (an action that reaches its own directory in a way
//! cigen can't follow), so no pass ever matches it. `validate` lists them, with the reason
//! `cigen explain` gives and what to change.

use super::floating::{ReplayChannels, Source, with_source};
use super::{FileHasher, PipelineValues, hash_job};
use crate::schema::CigenConfig;
use crate::skip_flow::{AlwaysRuns, SkipFlows};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

/// The warnings' code, stable for `--format json`.
pub const CODE: &str = "job_never_skips";

const USED_ONCE_FIX: &str = "make what it names something cigen can hash (a file by literal path, a \
                             defined value, an image or action it can resolve), or set `always_run: \
                             true` if the job should run every time";

/// Each job of `config`, in job order, that can never skip, with why and what to change. A job
/// that never skips by design (no `inputs`, `always_run`, the `cigen_install` job) isn't named.
pub fn warnings(config: &CigenConfig, root: &Path) -> Vec<String> {
    let Some(provider) = config.providers.first() else {
        return Vec::new();
    };
    let flows = SkipFlows::new(config);
    let mut out = Vec::new();
    let mut used: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    // Pins resolve to a fixed value: no network, and only what cigen can't hash at all is
    // used once.
    let source = Source::Fixed {
        channels: Rc::new(ReplayChannels::default()),
    };
    with_source(source, || {
        let mut files = FileHasher::new(None);
        for (job_id, job) in &config.jobs {
            // A job that sets `always_run` still has a hash, which the jobs that need it take in.
            let hashed = flows.of(job_id, provider).is_ok()
                || (job.always_run && flows.of(job_id, provider) == Err(AlwaysRuns::Configured));
            if hashed {
                used.insert(job_id, used_once(config, job_id, root, &mut files));
            }
        }
    });
    let needs = needed_jobs(config);
    for job_id in config.jobs.keys() {
        // A job that sets `always_run` runs every time by design, a step cigen refuses in it
        // included (its `generate` warning names the step once, #614).
        let always_run = config.jobs.get(job_id).is_some_and(|job| job.always_run);
        match flows.of(job_id, provider) {
            Err(reason) if by_design(&reason) || always_run => {}
            // The need that makes it, and why, by name (#614).
            Err(reason @ AlwaysRuns::NeedAlwaysRuns) => out.push(format!(
                "job `{job_id}` never skips{}: {}. To fix: {}",
                instances_note(config, job_id, &reason),
                crate::orchestrator::need_why(&flows, config, job_id, provider),
                fix(&reason)
            )),
            // The steps and words that set it off, and what to change for each, as `generate`
            // says (#430).
            Err(reason @ AlwaysRuns::UnplacedDirectory) => out.push(format!(
                "job `{job_id}` never skips{}: {}",
                instances_note(config, job_id, &reason),
                crate::orchestrator::unplaced_why(config, job_id, provider)
            )),
            Err(reason) => out.push(format!(
                "job `{job_id}` never skips{}: {reason}. To fix: {}",
                instances_note(config, job_id, &reason),
                fix(&reason)
            )),
            Ok(()) => {
                if let Some(warning) = used_once_warning(job_id, &used, &needs) {
                    out.push(warning);
                }
            }
        }
    }
    out
}

/// Why `job_id`'s hash never matches, when it holds a value used once: its own values, all
/// named, or else the need it inherits them from.
fn used_once_warning(
    job_id: &str,
    used: &BTreeMap<&str, BTreeSet<String>>,
    needs: &BTreeMap<String, BTreeSet<String>>,
) -> Option<String> {
    let values = used.get(job_id).filter(|values| !values.is_empty())?;
    let needed: Vec<&str> = needs
        .get(job_id)
        .into_iter()
        .flatten()
        .map(String::as_str)
        .filter(|need| used.get(need).is_some_and(|values| !values.is_empty()))
        .collect();
    let inherited: BTreeSet<&String> = needed.iter().flat_map(|need| &used[need]).collect();
    let own: Vec<&str> = values
        .iter()
        .filter(|value| !inherited.contains(value))
        .map(String::as_str)
        .collect();
    Some(match (own.is_empty(), needed.first()) {
        (true, Some(need)) => format!(
            "job `{job_id}` never skips: it needs `{need}`, whose hash holds a value used once, \
             so neither ever skips. To fix: fix `{need}` (`cigen explain {need}` says how)"
        ),
        _ => {
            // A refusal the script reader named carries its own hint (#525); anything else, the
            // generic one.
            let hints: BTreeSet<&str> = (own.iter())
                .filter_map(|value| crate::inputs::refusal_hint(value))
                .collect();
            let fix = match hints.is_empty() {
                true => USED_ONCE_FIX.to_string(),
                false => hints.into_iter().collect::<Vec<_>>().join(" "),
            };
            format!(
                "job `{job_id}` never skips: {}. To fix: {fix}",
                own.join("; ")
            )
        }
    })
}

/// The jobs each job's hash takes in (the config ids of the instances it waits for): a value
/// used once in one of them reaches the job's hash too.
pub(crate) fn needed_jobs(config: &CigenConfig) -> BTreeMap<String, BTreeSet<String>> {
    let owners: BTreeMap<String, String> = crate::orchestrator::JobDAG::build(config)
        .map(|dag| {
            dag.jobs()
                .values()
                .map(|job| (job.instance_id.clone(), job.job_id.clone()))
                .collect()
        })
        .unwrap_or_default();
    crate::orchestrator::hashed_needs(config)
        .unwrap_or_default()
        .into_iter()
        .map(|(job, needs)| {
            let ids = needs
                .into_iter()
                .map(|need| owners.get(&need).cloned().unwrap_or(need))
                .collect();
            (job, ids)
        })
        .collect()
}

/// For a `matrix:` job only some of whose instances can't place a directory, which ones: the
/// others skip as generated (`inputs::unplaced_instances`). Empty otherwise.
fn instances_note(config: &CigenConfig, job_id: &str, reason: &AlwaysRuns) -> String {
    let matrix = config
        .jobs
        .get(job_id)
        .is_some_and(|job| job.matrix.is_some());
    if !matrix || !matches!(reason, AlwaysRuns::UnplacedDirectory) {
        return String::new();
    }
    let (Ok(unplaced), Ok(all)) = (
        crate::inputs::unplaced_instances(config, job_id),
        crate::orchestrator::job_instances(config, job_id),
    ) else {
        return String::new();
    };
    if unplaced.is_empty() || unplaced.len() == all.len() {
        return String::new();
    }
    let names: Vec<String> = unplaced.keys().map(|name| format!("`{name}`")).collect();
    format!(
        " in its instance {} (its other instances can skip)",
        names.join(", ")
    )
}

/// A reason the config chose, or that cigen's design gives: nothing to warn about.
pub(crate) fn by_design(reason: &AlwaysRuns) -> bool {
    matches!(
        reason,
        AlwaysRuns::NoInputs
            | AlwaysRuns::Configured
            | AlwaysRuns::InstallBuilder
            | AlwaysRuns::UnsupportedProvider
    )
}

/// What to change for each reason a job gets no skip flow.
fn fix(reason: &AlwaysRuns) -> &'static str {
    match reason {
        AlwaysRuns::UnplacedDirectory => {
            "change into a literal directory (`cd api`, `working-directory: api`), or set \
             `always_run: true` if the job should run every time"
        }
        AlwaysRuns::NeedAlwaysRuns => {
            "give the jobs it needs `inputs`, so they can skip too (their own warnings name any \
             other reason)"
        }
        AlwaysRuns::CheckoutElsewhere(_) => {
            "check out this repository at the commit (leave out `ref`, `path`, `repository` and \
             the other options that change the files), or set `always_run: true`"
        }
        AlwaysRuns::ReusableCaller => {
            "cigen can't hash a reusable workflow; set `always_run: true` to say it runs every time"
        }
        AlwaysRuns::CircleciWindows => {
            "run it on a Linux executor, or set `always_run: true` to say it runs every time"
        }
        AlwaysRuns::NoInputs
        | AlwaysRuns::Configured
        | AlwaysRuns::InstallBuilder
        | AlwaysRuns::UnsupportedProvider => "nothing: it runs every time by design",
    }
}

/// Every value used once in the job's hash, as `cigen explain` describes it, its needed jobs'
/// included. A matrix job's entries share their inputs, so its first entry stands for them. A
/// job that doesn't hash is left to the errors that say so.
fn used_once(
    config: &CigenConfig,
    job_id: &str,
    root: &Path,
    files: &mut FileHasher,
) -> BTreeSet<String> {
    let entry = match config.jobs.get(job_id).and_then(|job| job.matrix.as_ref()) {
        Some(_) => crate::orchestrator::job_instances(config, job_id)
            .ok()
            .and_then(|instances| instances.into_iter().next())
            .and_then(|instance| serde_json::to_string(&instance.matrix_values).ok()),
        None => None,
    };
    let pipeline = PipelineValues::default();
    hash_job(
        config,
        job_id,
        root,
        files,
        None,
        None,
        entry.as_deref(),
        &pipeline,
    )
    .map(|hashed| hashed.used_once.into_iter().collect())
    .unwrap_or_default()
}
