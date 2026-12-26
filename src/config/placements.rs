//! A job's placements (#863): its other forms, each under a placement's name, one of which the
//! setup job may pick when the pipeline starts. [`place`] turns the config's job into one of its
//! placed forms, for `cigen hash --placement` and for the placed forms `generate` writes, so both
//! read the same definition. [`check`] refuses what a placed form can't do.
//!
//! A placed form has a hash of its own: its overrides, and the placement's name, are in its
//! definition. Its `needs` for the hash are its own and the default form's together, so a form
//! that starts sooner and waits for a job inside a step (and drops it from `needs`) still reruns
//! after a change only that job sees.

use super::{ConfigError, ErrorCode};
use crate::schema::{CigenConfig, Job, PlacedForm};
use anyhow::{Context, Result};
use std::collections::BTreeMap;

/// The form a `when_placed` job runs in a pipeline started with `force_default` (#964), which
/// places nothing: under the job's own name, so its check replaces the one a watcher's cancelled
/// job left red. No command places a job under it.
/// The exit status of `cigen plan --circleci-place` when the placements command couldn't be run
/// at all (the shell's 126, not executable, or 127, not found, as when its interpreter isn't on
/// the setup image). The setup job fails on it: that's a config error, where any other failure
/// of the command only warns.
pub const COULDNT_RUN_EXIT: i32 = 78;

pub const FORCED: &str = "forced";

/// Between a job's id and a placement's name in the generated placed form's id: `test__home`.
pub const SEPARATOR: &str = "__";

/// The id the generated config gives `job`'s form under `placement`.
pub fn form_id(job: &str, placement: &str) -> String {
    format!("{job}{SEPARATOR}{placement}")
}

/// `config` with job `job_id` replaced by its form under `placement`.
pub fn place(config: &mut CigenConfig, job_id: &str, placement: &str) -> Result<()> {
    let job = (config.jobs.get(job_id)).with_context(|| format!("job `{job_id}` isn't defined"))?;
    let form = job.placements.get(placement).with_context(|| {
        format!("job `{job_id}` has no placement `{placement}` (its `placements:` names it)")
    })?;
    let placed = placed_job(job, placement, form);
    config.jobs.insert(job_id.to_string(), placed);
    Ok(())
}

/// `job`'s form under `placement`: `form`'s keys in place of the job's own, its `needs` with the
/// job's own added for the hash ([`Job::placed_needs`] holds the form's own), and the placement's
/// name in `placed`.
pub fn placed_job(job: &Job, placement: &str, form: &PlacedForm) -> Job {
    let mut placed = job.clone();
    // The loader put the job's `after` in its `needs`, and the form's go in its own the same way.
    if form.needs.is_some() || form.after.is_some() {
        let after = form.after.clone().unwrap_or_else(|| job.after.clone());
        let mut own = (form.needs.clone()).unwrap_or_else(|| {
            (job.needs.iter())
                .filter(|need| !job.after.contains(need))
                .cloned()
                .collect()
        });
        for job_after in &after {
            if !own.contains(job_after) {
                own.push(job_after.clone());
            }
        }
        let mut both = own.clone();
        for need in &job.needs {
            if !both.contains(need) {
                both.push(need.clone());
            }
        }
        placed.placed_needs = Some(own);
        placed.needs = both;
        placed.after = after;
    }
    if let Some(steps) = &form.steps {
        placed.steps = steps.clone();
        // Indexes into the job's own steps (`check` refuses `steps` on a job with modules).
        placed.step_sources = Vec::new();
    }
    if let Some(circleci) = &form.circleci {
        placed.circleci = Some(circleci.clone());
    }
    if let Some(local_clone) = &form.local_clone {
        placed.local_clone = Some(local_clone.clone());
    }
    placed.placements = BTreeMap::new();
    placed.placed = Some(placement.to_string());
    placed.definition_digest = job.placement_digests.get(placement).cloned();
    placed
}

/// The placement names some job defines a command can place it under (never [`FORCED`]).
fn defined(config: &CigenConfig) -> std::collections::BTreeSet<&str> {
    (config.jobs.values())
        .flat_map(|job| job.placements.keys().map(String::as_str))
        .filter(|placement| *placement != FORCED)
        .collect()
}

/// What a placed form can't do, each an `invalid_placement` error at its key.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let defined = defined(config);
    let placing = config.jobs.values().any(|job| !job.placements.is_empty());
    let waiting = config.jobs.values().any(|job| !job.when_placed.is_empty());
    let top = |message: String, fix: &str| {
        ConfigError::new(ErrorCode::InvalidPlacement, message)
            .at(&["placements"])
            .suggest(fix)
    };
    if (placing || waiting) && config.placements.is_none() {
        errors.push(
            ConfigError::new(
                ErrorCode::InvalidPlacement,
                "a job has `placements:` or `when_placed:`, but the config has no top-level `placements: { command }` to choose them".to_string(),
            )
            .suggest("Add `placements: { command: <a script that prints job=placement lines> }` at the top level."),
        );
    }
    if config.placements.is_some()
        && config
            .providers
            .iter()
            .any(|provider| provider != "circleci")
    {
        errors.push(top(
            "`placements:` works on CircleCI only for now".to_string(),
            "Remove `placements:`, or generate for CircleCI alone.",
        ));
    }
    if let Some(placements) = &config.placements
        && placements.command.trim().is_empty()
    {
        errors.push(top(
            "`placements: { command }` is empty".to_string(),
            "Name the script that prints `job=placement` lines.",
        ));
    }
    for (name, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let id = job.config_id.as_deref().unwrap_or(name);
        let error = |path: &[&str], message: String, fix: &str| {
            let mut at = vec!["workflows", workflow, "jobs", id];
            at.extend_from_slice(path);
            ConfigError::new(ErrorCode::InvalidPlacement, message)
                .at(&at)
                .suggest(fix)
        };
        // Left out unless something is placed, so no job may wait for it.
        for (key, list) in [("needs", &job.needs), ("after", &job.after)] {
            for other in list {
                if config
                    .jobs
                    .get(other)
                    .is_some_and(|other| !other.when_placed.is_empty())
                {
                    errors.push(error(
                        &[key],
                        format!("job `{name}` has `{other}` in its `{key}`, which runs only when a job is placed (`when_placed`), so it would wait for a job that's left out"),
                        &format!("Take `{other}` out of `{key}`."),
                    ));
                }
            }
        }
        for placement in &job.when_placed {
            if !defined.contains(placement.as_str()) {
                errors.push(error(
                    &["when_placed"],
                    format!("job `{name}` waits for placement `{placement}`, but no job has a form under it"),
                    "Name a placement a job's `placements:` defines.",
                ));
            }
        }
        if job.placements.is_empty() {
            continue;
        }
        let forced = job.placements.contains_key(FORCED);
        if !job.when_placed.is_empty() && job.placements.keys().any(|key| key != FORCED) {
            errors.push(error(
                &["when_placed"],
                format!("job `{name}` has placements of its own, so it can't also wait for one with `when_placed` (its one form may be `{FORCED}`)"),
                "Keep one of them.",
            ));
        }
        if forced && job.when_placed.is_empty() {
            errors.push(error(
                &["placements", FORCED],
                format!("job `{name}` has a `{FORCED}` form, but only a `when_placed` job has a `{FORCED}` form: every other job runs as written in a forced pipeline"),
                "Rename the placement, or give the job `when_placed:`.",
            ));
        }
        let force_default = (config.placements.as_ref())
            .is_some_and(|placements| placements.force_default.is_some());
        if forced && !force_default {
            errors.push(error(
                &["placements", FORCED],
                format!("job `{name}`'s `{FORCED}` form runs in a pipeline started with the top level's `force_default`, so it needs `placements: {{ force_default }}`"),
                "Add `force_default: <a parameter name>` to the top-level `placements:`.",
            ));
        }
        if forced && config.providers.iter().any(|provider| provider == "github") {
            errors.push(error(
                &["placements", FORCED],
                format!("job `{name}`'s `{FORCED}` form runs in a CircleCI pipeline started with `force_default`, and GitHub Actions has no `force_default`"),
                &format!("Remove the `{FORCED}` form, or generate for CircleCI alone."),
            ));
        }
        for (key, set) in [
            ("matrix", job.matrix.is_some()),
            ("after_all", job.after_all),
        ] {
            if set {
                errors.push(error(
                    &[key],
                    format!(
                        "job `{name}` has `placements:`, which a job with `{key}` can't have yet"
                    ),
                    &format!("Remove `{key}` or `placements:`."),
                ));
            }
        }
        for (placement, form) in &job.placements {
            let at = |key: &str| ["placements", placement.as_str(), key].map(str::to_string);
            if placement.is_empty()
                || !placement
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                || placement.contains(SEPARATOR)
            {
                errors.push(error(
                    &["placements", placement],
                    format!("placement `{placement}` of job `{name}`: a placement's name holds only letters, digits, `_` and `-`, and no `{SEPARATOR}`"),
                    "Rename the placement.",
                ));
            }
            // A parallel form would need a recorder of its own, which isn't generated yet.
            let circleci = form.circleci.as_ref().or(job.circleci.as_ref());
            let parallel = (circleci.and_then(|circleci| circleci.get("parallelism")))
                .is_some_and(|value| value.as_u64() != Some(1));
            if parallel {
                let key = if form.circleci.is_some() {
                    vec!["placements", placement.as_str(), "circleci", "parallelism"]
                } else {
                    vec!["circleci", "parallelism"]
                };
                errors.push(error(
                    &key,
                    format!("job `{name}`'s form under `{placement}` runs in parallel, which a placed form can't do yet"),
                    "Give the form a `circleci:` without `parallelism`.",
                ));
            }
            let form_id = form_id(name, placement);
            if config.jobs.contains_key(&form_id) {
                errors.push(error(
                    &["placements", placement],
                    format!("job `{name}`'s form under `{placement}` is generated as `{form_id}`, which is also a job's name"),
                    "Rename the placement or the job.",
                ));
            }
            if form.steps.is_some() && !job.modules.is_empty() {
                let path = at("steps");
                errors.push(error(
                    &path.iter().map(String::as_str).collect::<Vec<_>>(),
                    format!("job `{name}` has modules, so its form under `{placement}` can't replace its steps: the modules' steps would be lost"),
                    "Leave `steps` out of the form, or move the job's modules into steps of its own.",
                ));
            }
            for (key, list) in [("needs", &form.needs), ("after", &form.after)] {
                for other in list.iter().flatten() {
                    let known = (config.jobs.get(other))
                        .is_some_and(|other| other.workflow == job.workflow);
                    if other == name || !known {
                        let path = at(key);
                        errors.push(error(
                            &path.iter().map(String::as_str).collect::<Vec<_>>(),
                            format!("job `{name}`'s form under `{placement}` has `{other}` in its `{key}`, which isn't another job of its workflow"),
                            "Name another job of the workflow.",
                        ));
                    }
                }
            }
        }
    }
    errors
}
