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
mod entries;
mod rewrite;

#[cfg(test)]
mod after_tests;
#[cfg(test)]
mod flags_tests;

use anyhow::{Context, Result, bail};
use entries::{after_edges, check_names, workflows};
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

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

/// `--store-url`: looks every job with a hash in `hash_dir` up in the store, and writes each one
/// found into `passed_dir` with its hash, as the cache lookups would. Whatever goes wrong (no
/// token, the store down, slow, refusing or wrong) writes nothing, with a warning, so every job
/// runs.
pub fn look_up(
    url: &str,
    s3: &super::store_env::S3Args,
    generation: u32,
    hash_dir: &Path,
    passed_dir: &Path,
) -> Result<()> {
    let mut hashes = std::collections::BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(hash_dir) {
        for entry in entries.flatten() {
            let (Ok(name), Ok(hash)) = (
                entry.file_name().into_string(),
                std::fs::read_to_string(entry.path()),
            ) else {
                continue;
            };
            if entry.path().is_file() {
                hashes.insert(name, hash.trim().to_string());
            }
        }
    }
    let hits = super::plan_github::store::store_hits(url, s3, generation, &hashes);
    std::fs::create_dir_all(passed_dir)
        .with_context(|| format!("creating {}", passed_dir.display()))?;
    for (name, hit) in hits {
        if hit == "true" {
            let path = passed_dir.join(&name);
            std::fs::write(&path, &hashes[&name])
                .with_context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok(())
}

/// Writes `main` without the passed jobs to `output`. With `hash_dir`, a job's pass counts only
/// if its file holds the job's hash from there. If it can't plan, it writes `main` unchanged,
/// so every job runs.
///
/// With `flags_dir` (written by `cigen flags`), the jobs its `off` lists, which wait for a commit
/// flag that isn't set, are left out too, whether they passed or not. A missing `off` leaves
/// none out: every job runs, the flag-gated ones too.
pub fn continue_config(
    main: &Path,
    passed_dir: &Path,
    hash_dir: Option<&Path>,
    flags_dir: Option<&Path>,
    after: &[String],
    output: &Path,
) -> Result<()> {
    let original =
        std::fs::read_to_string(main).with_context(|| format!("reading {}", main.display()))?;
    let passed = passed_jobs(passed_dir, hash_dir);
    let off = flags_dir.map(flagged_off).unwrap_or_default();
    let channels = hash_dir.map(channels::read).unwrap_or_default();
    let planned = match after_edges(after)
        .and_then(|after| plan_with_off(&original, &passed, &off, &channels, &after))
    {
        Ok(planned) => {
            if !planned.off.is_empty() {
                let names: Vec<_> = planned.off.iter().cloned().collect();
                println!(
                    "cigen plan: leaving out {} (waiting for a commit flag that isn't set)",
                    names.join(", ")
                );
            }
            if planned.skipped.is_empty() {
                println!("cigen plan: every job runs");
            } else {
                let names: Vec<_> = planned.skipped.into_iter().collect();
                println!("cigen plan: skipping {} (passed)", names.join(", "));
            }
            if !planned.dropped_approvals.is_empty() {
                let names: Vec<_> = planned.dropped_approvals.into_iter().collect();
                println!(
                    "cigen plan: leaving out {} (nothing left waits on it)",
                    names.join(", ")
                );
            }
            planned.text
        }
        Err(error) => {
            eprintln!(
                "warning: cigen plan can't plan {}, so every job runs: {error:#}",
                main.display()
            );
            original
        }
    };
    std::fs::write(output, planned).with_context(|| format!("writing {}", output.display()))
}

/// The jobs `cigen flags` listed in `<dir>/off`. A missing file lists none.
fn flagged_off(dir: &Path) -> BTreeSet<String> {
    std::fs::read_to_string(dir.join("off"))
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The jobs with a file in `dir` (holding the job's hash from `hash_dir`, when given). A
/// missing directory means none passed.
fn passed_jobs(dir: &Path, hash_dir: Option<&Path>) -> BTreeSet<String> {
    let read = |path: &Path| std::fs::read_to_string(path).map(|text| text.trim().to_string());
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter(|entry| {
            let Some(hashes) = hash_dir else {
                return true;
            };
            match (read(&entry.path()), read(&hashes.join(entry.file_name()))) {
                (Ok(passed), Ok(hash)) if !hash.is_empty() && passed == hash => true,
                _ => {
                    eprintln!(
                        "cigen plan: the pass found for {} isn't for its current hash, so it runs",
                        entry.file_name().to_string_lossy()
                    );
                    false
                }
            }
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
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
/// `channels` its plan resolved (job name → JSON). A job in a staying job's `after`, an
/// `(entry, required job)` pair in `after`, may still leave: that job consumes nothing from it.
#[cfg(test)]
pub fn plan(
    text: &str,
    passed: &BTreeSet<String>,
    channels: &BTreeMap<String, String>,
    after: &BTreeSet<(String, String)>,
) -> Result<Planned> {
    plan_with_off(text, passed, &BTreeSet::new(), channels, after)
}

/// [`plan`], also leaving out the `off` jobs, which wait for a commit flag that isn't set. A job
/// that stays and requires one is an error (generation refuses such a config), so the caller
/// continues with every job.
pub fn plan_with_off(
    text: &str,
    passed: &BTreeSet<String>,
    off: &BTreeSet<String>,
    channels: &BTreeMap<String, String>,
    after: &BTreeSet<(String, String)>,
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
                    if after.contains(&(entry.name.clone(), required.clone())) {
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
        if let Some((job, missing)) = after.difference(&order_only).next() {
            bail!("`--after {job}={missing}`: `{job}` doesn't require `{missing}`");
        }
        // An approval in a job's `after` still holds that job back: it passes nothing on, but
        // leaving it out would run the job unapproved.
        for (job, required) in &order_only {
            if approvals.contains(required) {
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
    let gained = approvals::kept(&names, &approvals, &requires_of, &mut leaving);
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
    rewrite::add_requires(&mut root, &gained)?;
    rewrite::without(&mut root, &leaving, &gates)?;
    rewrite::check_requires(&root)?;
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
