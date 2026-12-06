//! Taking jobs out of a CircleCI config: their workflow entries, their names in `requires`,
//! and the gates' lists of jobs to check; and adding the approvals a job must now require.

use super::GATE_JOBS;
use super::entries::{entry, key, required_name, workflows};
use anyhow::{Result, bail};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// `root` without the `leaving` entries.
pub fn without(
    root: &mut Value,
    leaving: &BTreeSet<String>,
    gates: &BTreeSet<String>,
) -> Result<()> {
    if let Some(Value::Mapping(workflows)) = root.get_mut("workflows") {
        for (name, workflow) in workflows.iter_mut() {
            let Some(Value::Sequence(jobs)) = workflow.get_mut("jobs") else {
                continue;
            };
            let mut kept = Vec::new();
            for item in jobs.drain(..) {
                if leaving.contains(&entry(&item)?.name) {
                    continue;
                }
                kept.push(without_requires(item, leaving)?);
            }
            if kept.is_empty() {
                bail!("workflow {name:?} would have no jobs left");
            }
            *jobs = kept;
        }
    }
    trim_gates(root, leaving, gates);
    Ok(())
}

/// Adds to each job's entry (by the name `requires` call it) the jobs `gained` gives it, after
/// those it has.
pub fn add_requires(root: &mut Value, gained: &BTreeMap<String, BTreeSet<String>>) -> Result<()> {
    if gained.is_empty() {
        return Ok(());
    }
    let Some(Value::Mapping(workflows)) = root.get_mut("workflows") else {
        return Ok(());
    };
    for (_, workflow) in workflows.iter_mut() {
        let Some(Value::Sequence(jobs)) = workflow.get_mut("jobs") else {
            continue;
        };
        for item in jobs.iter_mut() {
            let (job, name) = {
                let entry = entry(item)?;
                (entry.job, entry.name)
            };
            let Some(adding) = gained.get(&name) else {
                continue;
            };
            if let Value::String(_) = item {
                let mut single = Mapping::new();
                single.insert(key(&job), Value::Mapping(Mapping::new()));
                *item = Value::Mapping(single);
            }
            let Value::Mapping(single) = item else {
                continue;
            };
            let settings = single.values_mut().next().expect("one entry");
            if settings.is_null() {
                *settings = Value::Mapping(Mapping::new());
            }
            let Value::Mapping(settings) = settings else {
                continue;
            };
            let requires = settings
                .entry(key("requires"))
                .or_insert_with(|| Value::Sequence(Vec::new()));
            let Value::Sequence(items) = requires else {
                bail!("job `{name}`'s `requires` must be a list");
            };
            let have: BTreeSet<String> = items.iter().map(required_name).collect::<Result<_>>()?;
            for required in adding.iter().filter(|required| !have.contains(*required)) {
                items.push(key(required));
            }
        }
    }
    Ok(())
}

/// `item` with the leaving jobs taken out of its `requires`.
fn without_requires(mut item: Value, leaving: &BTreeSet<String>) -> Result<Value> {
    let Value::Mapping(single) = &mut item else {
        return Ok(item);
    };
    let Some(Value::Mapping(settings)) = single.values_mut().next() else {
        return Ok(item);
    };
    if let Some(Value::Sequence(items)) = settings.get_mut(key("requires")) {
        let mut kept = Vec::new();
        for required in items.drain(..) {
            if !leaving.contains(&required_name(&required)?) {
                kept.push(required);
            }
        }
        if kept.is_empty() {
            settings.remove(key("requires"));
        } else {
            *items = kept;
        }
    }
    Ok(item)
}

/// Takes the leaving jobs out of each gate's list of jobs to check (`job`, or
/// `job:<containers>`). A gate left with nothing to check has no workspace to attach.
fn trim_gates(root: &mut Value, leaving: &BTreeSet<String>, gates: &BTreeSet<String>) {
    let Some(Value::Mapping(jobs)) = root.get_mut("jobs") else {
        return;
    };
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
        *list = list
            .split_whitespace()
            .filter(|item| {
                let job = item.split_once(':').map_or(*item, |(job, _)| job);
                !leaving.contains(job)
            })
            .collect::<Vec<_>>()
            .join(" ");
        if list.is_empty()
            && let Some(Value::Sequence(steps)) = gate.get_mut("steps")
        {
            steps.retain(|step| step.get("attach_workspace").is_none());
        }
    }
}

/// Every remaining `requires` names an entry still in its own workflow: whatever the name
/// model missed, the planned config must still compile.
pub fn check_requires(root: &Value) -> Result<()> {
    for (workflow, entries) in workflows(root)? {
        let names: BTreeSet<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        for entry in &entries {
            for required in entry.requires()? {
                if !names.contains(required.as_str()) {
                    bail!(
                        "in workflow `{workflow}`, `{}` would require `{required}`, which isn't in the planned workflow",
                        entry.name
                    );
                }
            }
        }
    }
    Ok(())
}
