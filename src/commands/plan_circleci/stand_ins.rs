//! Stand-ins (`when_skipped:`, #573): the continued config defines `cigen_skipped_<job>` for each
//! job with one, with no workflow entry. When the plan skips the job on its pass, the stand-in
//! takes its place: an entry in the job's workflow with the job's `context` and `filters`,
//! requiring nothing, since it takes nothing the job or its needs make. A job that still requires
//! the skipped job (an `after` or `restores` edge, which the plan leaves out) requires the
//! stand-in instead, so a job that finishes a report waits for the skip to be reported. The gate
//! requires it with any finished status and checks its marker, so a stand-in that fails fails
//! the gate.
//!
//! A job left out for another reason (its `triggers:`, `changed_from_main`, a commit flag that
//! isn't set) gets no stand-in, and neither does any job when the plan doesn't run: the config
//! as written has no stand-in entries.

use super::GATE_JOBS;
use super::entries::{entry, key};
use anyhow::{Result, bail};
use cigen::planning::STAND_IN_PREFIX;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The settings a stand-in's entry takes from its job's entry.
const TAKEN: &[&str] = &["context", "filters"];

/// Adds a stand-in for each `skipped` job (by entry name) that has one, and puts it in the gates'
/// lists. Returns the `requires` the jobs that still require a skipped job gain: its stand-in.
pub fn apply(
    root: &mut Value,
    skipped: &BTreeSet<String>,
    gates: &BTreeSet<String>,
) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let defined: BTreeSet<String> = match root.get("jobs") {
        Some(Value::Mapping(jobs)) => jobs
            .keys()
            .filter_map(Value::as_str)
            .filter(|name| name.starts_with(STAND_IN_PREFIX))
            .map(str::to_string)
            .collect(),
        _ => BTreeSet::new(),
    };
    let mut gained: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if defined.is_empty() || skipped.is_empty() {
        return Ok(gained);
    }
    let mut added = Vec::new();
    if let Some(Value::Mapping(workflows)) = root.get_mut("workflows") {
        for (_, workflow) in workflows.iter_mut() {
            let Some(Value::Sequence(jobs)) = workflow.get_mut("jobs") else {
                continue;
            };
            // The skipped entries with a stand-in, by entry name: the stand-in and its entry.
            let mut standing: BTreeMap<String, (String, Value)> = BTreeMap::new();
            for item in jobs.iter() {
                let entry = entry(item)?;
                let stand_in = format!("{STAND_IN_PREFIX}{}", entry.job);
                if !skipped.contains(&entry.name) || !defined.contains(&stand_in) {
                    continue;
                }
                // The stand-in is named after the job, so an entry with a name of its own could
                // share it with another entry of the same job. cigen never generates one
                // (`name:` and `matrix` are refused, and a placed form keeps the job's name).
                if entry.name != entry.job {
                    bail!(
                        "the plan would replace entry `{}` of job `{}` with the job's stand-in, but a stand-in needs an entry named after its job: regenerate the config with `cigen generate`",
                        entry.name,
                        entry.job
                    );
                }
                let mut settings = Mapping::new();
                for name in TAKEN {
                    if let Some(value) = entry.settings.and_then(|s| s.get(key(name))) {
                        settings.insert(key(name), value.clone());
                    }
                }
                let mut single = Mapping::new();
                single.insert(key(&stand_in), Value::Mapping(settings));
                standing.insert(entry.name.clone(), (stand_in, Value::Mapping(single)));
            }
            if standing.is_empty() {
                continue;
            }
            for item in jobs.iter() {
                let entry = entry(item)?;
                if gates.contains(&entry.name) || skipped.contains(&entry.name) {
                    continue;
                }
                for required in entry.requires()? {
                    if let Some((stand_in, _)) = standing.get(&required) {
                        gained
                            .entry(entry.name.clone())
                            .or_default()
                            .insert(stand_in.clone());
                    }
                }
            }
            let names: Vec<String> = standing.values().map(|(name, _)| name.clone()).collect();
            for item in jobs.iter_mut() {
                let is_gate = gates.contains(&entry(item)?.name);
                if is_gate {
                    require_terminal(item, &names);
                }
            }
            jobs.extend(standing.into_values().map(|(_, item)| item));
            added.extend(names);
        }
    }
    // Each gate checks the stand-ins' markers. A config with several workflows has a gate per
    // workflow, and each lists only its own jobs: a stand-in joins the list that held its job.
    if let Some(Value::Mapping(jobs)) = root.get_mut("jobs") {
        for (name, gate) in jobs.iter_mut() {
            if !name.as_str().is_some_and(|name| gates.contains(name)) {
                continue;
            }
            let Some(Value::String(list)) = gate
                .get_mut("environment")
                .and_then(|env| env.get_mut(GATE_JOBS))
            else {
                continue;
            };
            let listed: BTreeSet<String> = list
                .split_whitespace()
                .map(|item| {
                    item.split_once(':')
                        .map_or(item, |(job, _)| job)
                        .to_string()
                })
                .collect();
            for stand_in in &added {
                let job = &stand_in[STAND_IN_PREFIX.len()..];
                if listed.contains(job) && !listed.contains(stand_in) {
                    list.push(' ');
                    list.push_str(stand_in);
                }
            }
        }
    }
    Ok(gained)
}

/// Adds `names` to a gate entry's `requires`, each with any finished status.
fn require_terminal(item: &mut Value, names: &[String]) {
    if let Value::String(name) = item {
        let mut single = Mapping::new();
        single.insert(key(name), Value::Mapping(Mapping::new()));
        *item = Value::Mapping(single);
    }
    let Value::Mapping(single) = item else {
        return;
    };
    let Some(settings) = single.values_mut().next() else {
        return;
    };
    if settings.is_null() {
        *settings = Value::Mapping(Mapping::new());
    }
    let Value::Mapping(settings) = settings else {
        return;
    };
    let requires = settings
        .entry(key("requires"))
        .or_insert_with(|| Value::Sequence(Vec::new()));
    if let Value::Sequence(items) = requires {
        for name in names {
            let mut status = Mapping::new();
            status.insert(key(name), Value::String("terminal".into()));
            items.push(Value::Mapping(status));
        }
    }
}
