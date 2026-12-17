//! `cigen plan --circleci-continue`: the config to continue a CircleCI pipeline with, without
//! the jobs whose passes were found. A job is left out only if every job that requires it is
//! left out too (a job that runs may need what an upstream job produces), and an approval is
//! left out when everything waiting on it is. The gate (`cigen_gate`, or
//! `cigen_gate_<workflow>` with several workflows) always stays, requiring only the jobs that
//! remain. A recorder (`cigen_record_<job>`, which records a parallel job's pass) leaves with
//! its job, and never keeps it.
//!
//! It plans only what it can model, and continues with the config unchanged otherwise: a
//! `matrix` entry, or the same name for different jobs in two workflows. Before writing, it
//! checks that every remaining `requires` names an entry still in its workflow.

mod approvals;
pub(crate) mod channels;
mod continuation;
mod entries;
mod images;
mod look_up;
pub mod placements;
mod restores;
mod rewrite;
mod stale;
mod stand_ins;

#[cfg(test)]
mod after_tests;
#[cfg(test)]
mod flags_tests;
#[cfg(test)]
mod stand_ins_tests;

use anyhow::{Context, Result, bail};
pub use continuation::continue_config;
use entries::{check_names, workflows};
pub use images::fill_images;
pub use look_up::look_up;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The job that stands for the whole workflow in required checks.
pub const GATE: &str = "cigen_gate";
/// The gate's variable listing the jobs it checks, space-separated.
pub const GATE_JOBS: &str = "CIGEN_GATE_JOBS";
use cigen::skip_flow::{CIRCLECI_RECORDER_PREFIX, CIRCLECI_RECORDS_VAR};

/// The recorders in `root`: a job named `cigen_record_<job>` with `CIGEN_RECORDS: <job>` in its
/// `environment`, keyed by name, with the job it records.
fn recorders(root: &Value) -> BTreeMap<String, String> {
    let Some(jobs) = root.get("jobs").and_then(Value::as_mapping) else {
        return BTreeMap::new();
    };
    jobs.iter()
        .filter_map(|(name, job)| {
            let name = name.as_str()?;
            let records = job
                .get("environment")?
                .get(CIRCLECI_RECORDS_VAR)?
                .as_str()?;
            (name.strip_prefix(CIRCLECI_RECORDER_PREFIX) == Some(records))
                .then(|| (name.to_string(), records.to_string()))
        })
        .collect()
}

/// The gates in `root`: a job named `cigen_gate`, or `cigen_gate_<workflow>` for one of its
/// workflows, that has `CIGEN_GATE_JOBS` in its `environment`. Anything else is the user's job,
/// whose `requires` keep the jobs it needs (cigen reserves `cigen_` ids, but the plan doesn't
/// rely on that).
fn gates(root: &Value) -> BTreeSet<String> {
    let workflows: Vec<&str> = root
        .get("workflows")
        .and_then(Value::as_mapping)
        .map(|workflows| workflows.keys().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let Some(jobs) = root.get("jobs").and_then(Value::as_mapping) else {
        return BTreeSet::new();
    };
    jobs.iter()
        .filter_map(|(name, job)| {
            let name = name.as_str()?;
            let named = name == GATE
                || name
                    .strip_prefix("cigen_gate_")
                    .is_some_and(|workflow| workflows.contains(&workflow));
            let checks = job
                .get("environment")
                .and_then(|env| env.get(GATE_JOBS))
                .is_some_and(Value::is_string);
            (named && checks).then(|| name.to_string())
        })
        .collect()
}

#[derive(Debug)]
pub struct Planned {
    /// The config to continue with.
    pub text: String,
    /// The passed jobs it leaves out.
    pub skipped: BTreeSet<String>,
    /// The jobs it leaves out because they wait for a commit flag that isn't set.
    pub off: BTreeSet<String>,
    /// The approval jobs it leaves out, since everything after them was.
    pub dropped_approvals: BTreeSet<String>,
}

/// Plans `text` with the `passed` jobs left out, and each job that runs given the Rust
/// `channels` and command outputs its plan resolved (job name → variable → JSON). A job in a staying job's `after`, an
/// `(entry, required job)` pair in `after`, may still leave: that job consumes nothing from it.
#[cfg(test)]
pub fn plan(
    text: &str,
    passed: &BTreeSet<String>,
    channels: &channels::Handed,
    after: &BTreeSet<(String, String)>,
) -> Result<Planned> {
    let edges = after.iter().map(|edge| (edge.clone(), "--after")).collect();
    plan_with_off(
        text,
        passed,
        &BTreeSet::new(),
        channels,
        &edges,
        &BTreeMap::new(),
    )
}

/// What `--circleci-continue` places (#863): the choices the place step wrote, each job's forms,
/// and the jobs that run only when some job is placed under one of their placements.
#[derive(Debug, Default)]
pub struct Placing {
    pub file: Option<std::path::PathBuf>,
    pub forms: Vec<placements::Form>,
    pub when_placed: BTreeMap<String, BTreeSet<String>>,
}

/// The order-only edges a plan may leave a job's need out over, `(job, need)`, each with the
/// flag that gave it (`--after` or `--restores`), for the error when it's wrong.
pub type Edges = BTreeMap<(String, String), &'static str>;

/// [`plan`], also leaving out the `off` jobs, which wait for a commit flag that isn't set. A job
/// that stays and requires one is an error (generation refuses such a config), so the caller
/// continues with every job. `hashes` holds each job's hash file, which a job that restores a
/// skipped need's outputs takes the checksum of (`restores.rs`).
pub fn plan_with_off(
    text: &str,
    passed: &BTreeSet<String>,
    off: &BTreeSet<String>,
    channels: &channels::Handed,
    after: &Edges,
    hashes: &BTreeMap<String, Vec<u8>>,
) -> Result<Planned> {
    let mut root: Value = serde_yaml::from_str(text).context("parsing the config")?;
    root.apply_merge().context("applying `<<` merge keys")?;

    let gates = gates(&root);
    let recorders = recorders(&root);
    let (names, approvals, dependents, requires_of) = {
        let workflows = workflows(&root)?;
        check_names(&workflows)?;
        let mut names = BTreeSet::new();
        let mut approvals = BTreeSet::new();
        // Who requires whom. The gate requires everything, and a recorder leaves with its job,
        // so neither keeps a job.
        let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        // The `after` edges found as `requires`: one that isn't would be a generation bug.
        let mut order_only = BTreeSet::new();
        // Every `requires` edge, `after` ones too.
        let mut requires_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (_, entries) in &workflows {
            for entry in entries.iter().filter(|entry| {
                !gates.contains(&entry.name) && !recorders.contains_key(&entry.name)
            }) {
                for required in entry.requires()? {
                    requires_of
                        .entry(entry.name.clone())
                        .or_default()
                        .push(required.clone());
                    if after.contains_key(&(entry.name.clone(), required.clone())) {
                        order_only.insert((entry.name.clone(), required));
                        continue;
                    }
                    dependents
                        .entry(required)
                        .or_default()
                        .insert(entry.name.clone());
                }
                if entry.is_approval() {
                    approvals.insert(entry.name.clone());
                }
                names.insert(entry.name.clone());
            }
        }
        if let Some(((job, need), flag)) =
            after.iter().find(|(edge, _)| !order_only.contains(*edge))
        {
            let unknown = [job, need].into_iter().find(|name| !names.contains(*name));
            match unknown {
                Some(name) => bail!("`{flag} {job}={need}`: there's no job called `{name}`"),
                None => bail!("`{flag} {job}={need}`: `{job}` doesn't require `{need}`"),
            }
        }
        // An approval in a job's `after` still holds that job back: it passes nothing on, but
        // leaving it out would run the job unapproved.
        // One the pipeline leaves out (`off`: its `triggers:` or `changed_from_main`) isn't there to
        // hold anything back (#839).
        for (job, required) in &order_only {
            if approvals.contains(required) && !off.contains(required) {
                dependents
                    .entry(required.clone())
                    .or_default()
                    .insert(job.clone());
            }
        }
        (names, approvals, dependents, requires_of)
    };

    // Passed jobs, and approvals something waits on, can go; then keep each one that something
    // staying requires, until nothing changes.
    let off: BTreeSet<String> = names.intersection(off).cloned().collect();
    let mut leaving: BTreeSet<String> = names.intersection(passed).cloned().collect();
    leaving.extend(off.iter().cloned());
    leaving.extend(
        approvals
            .iter()
            .filter(|name| dependents.contains_key(*name))
            .cloned(),
    );
    loop {
        let kept: Vec<String> = leaving
            .iter()
            .filter(|job| {
                dependents
                    .get(*job)
                    .is_some_and(|deps| deps.iter().any(|dep| !leaving.contains(dep)))
            })
            .cloned()
            .collect();
        if kept.is_empty() {
            break;
        }
        if let Some(job) = kept.iter().find(|job| off.contains(*job)) {
            bail!(
                "`{job}` waits for a commit flag that isn't set, but a job that stays requires it"
            );
        }
        for job in kept {
            leaving.remove(&job);
        }
    }
    let gained = approvals::kept(&names, &approvals, &requires_of, &off, &mut leaving);
    let (mut dropped_approvals, mut skipped): (BTreeSet<String>, BTreeSet<String>) = leaving
        .iter()
        .cloned()
        .partition(|name| approvals.contains(name));
    skipped.retain(|name| !off.contains(name));
    if skipped.is_empty() && off.is_empty() {
        // An approval goes only with a job that skips.
        leaving.clear();
        dropped_approvals.clear();
    }
    // Rewriting writes every value as YAML 1.2 read it; a plain scalar CircleCI's YAML 1.1
    // reads differently (`default: no`, `RETRIES: 1_000`) would change meaning.
    let ambiguous = cigen::yaml11::plain_scalars_read_differently(text)?;
    // With nothing to skip, the config is rewritten only to hand jobs their Rust channels, and
    // left as it is when it can't be: each job then resolves its channels itself.
    if skipped.is_empty() && off.is_empty() && (channels.is_empty() || !ambiguous.is_empty()) {
        return Ok(Planned {
            text: text.to_string(),
            skipped,
            off,
            dropped_approvals,
        });
    }
    if !ambiguous.is_empty() {
        let listed: Vec<String> = ambiguous
            .iter()
            .take(5)
            .map(|found| format!("`{}` (line {})", found.value, found.line))
            .collect();
        bail!(
            "it has unquoted values that CircleCI's YAML 1.1 reads differently from YAML 1.2: {}",
            listed.join(", ")
        );
    }
    // A leaving job's recorder has nothing to record.
    let idle: Vec<String> = recorders
        .iter()
        .filter(|(_, job)| leaving.contains(*job))
        .map(|(name, _)| name.clone())
        .collect();
    leaving.extend(idle);
    // Before `without`, which drops a gate's workspace when its list empties: a stand-in joins it.
    let mut gained = gained;
    for (job, stand_ins) in stand_ins::apply(&mut root, &skipped, &gates)? {
        gained.entry(job).or_default().extend(stand_ins);
    }
    rewrite::add_requires(&mut root, &gained)?;
    rewrite::without(&mut root, &leaving, &gates)?;
    rewrite::check_requires(&root)?;
    restores::apply(&mut root, after, &leaving, hashes)?;
    channels::apply(&mut root, channels);
    // JSON is YAML, and quotes every string: re-serialised YAML would write `"yes"`, `"1:20"`
    // or `"1_000"` bare, and CircleCI reads YAML 1.1, where those are a boolean and numbers.
    let text = serde_json::to_string_pretty(&root).context("writing the planned config")?;
    Ok(Planned {
        text: format!("{text}\n"),
        skipped,
        off,
        dropped_approvals,
    })
}
