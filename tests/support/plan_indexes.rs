//! The plan's per-job outputs are named by index (`plan_3`, `hash_3`), and a job that read
//! another job's index would run or skip on that job's decision, before it computed anything
//! and with no warning. This checks a generated workflow: the plan job's hashes, lookups and
//! decide step number the jobs alike, and every job (and the gate) reads only the indexes of
//! itself and the jobs it needs.

use regex::Regex;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// A read of a step's `hash_<n>` output.
static HASH_READ: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"outputs\.hash_([0-9]+)\b").unwrap());
/// A read of a lookup step or an indexed step output, in the plan job's own outputs.
static INDEXED_READ: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:lookup_|outputs\.[a-z_]+?_)([0-9]+)\b").unwrap());
/// A read of the plan's output that says what a job records: its hash, whether it was queued,
/// and the commit that passed.
static RECORD_READ: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"outputs\.(?:hash|queued|passed_sha)_([0-9]+)\b").unwrap());

const PLAN_JOB: &str = "cigen_plan";

/// Every string in `value`, with the path to it.
fn strings<'a>(value: &'a Value, path: String, out: &mut Vec<(String, &'a str)>) {
    match value {
        Value::String(text) => out.push((path, text)),
        Value::Sequence(items) => {
            for (index, item) in items.iter().enumerate() {
                strings(item, format!("{path}[{index}]"), out);
            }
        }
        Value::Mapping(map) => {
            for (key, item) in map {
                let key = key.as_str().unwrap_or("?");
                strings(item, format!("{path}.{key}"), out);
            }
        }
        _ => {}
    }
}

/// The indexes of the plan's outputs `text` reads (`needs.cigen_plan.outputs.<prefix>_<n>`).
fn indexes(text: &str) -> BTreeSet<usize> {
    let read = Regex::new(&format!(r"needs\.{PLAN_JOB}\.outputs\.[a-z_]+?_([0-9]+)\b")).unwrap();
    read.captures_iter(text)
        .map(|found| found[1].parse().unwrap())
        .collect()
}

/// The jobs `text` names as `needs.<job>.`, the plan job aside.
fn named(text: &str) -> Vec<String> {
    let need = Regex::new(r"needs\.([A-Za-z_][A-Za-z0-9_-]*)\.").unwrap();
    need.captures_iter(text)
        .map(|found| found[1].to_string())
        .filter(|job| job != PLAN_JOB)
        .collect()
}

/// `(job, index)` pairs that `pattern` (with the job's name, then its index) finds in `text`.
fn pairs(pattern: &str, text: &str) -> Vec<(String, usize)> {
    Regex::new(pattern)
        .unwrap()
        .captures_iter(text)
        .map(|found| (found[1].to_string(), found[2].parse().unwrap()))
        .collect()
}

/// The plan job's numbering, which its hashes and decide steps must agree on.
fn numbering(plan: &Value) -> Result<BTreeMap<String, usize>, String> {
    let mut hashes = BTreeMap::new();
    let mut decided = BTreeMap::new();
    let mut hits = BTreeMap::new();
    let mut lookups = BTreeMap::new();
    let mut planned = BTreeMap::new();
    for step in plan["steps"].as_sequence().into_iter().flatten() {
        let run = step["run"].as_str().unwrap_or("");
        if run.contains("--github-hashes") {
            hashes.extend(pairs(r"--github-job '?([^#' ]+)#([0-9]+)", run));
        }
        if run.contains("--github-decide") {
            decided.extend(pairs(r"--github-job '?([^#' ]+)#([0-9]+)", run));
            hits.extend(pairs(r#"--hit "([^=]+)=\$CIGEN_PLANNED_([0-9]+)""#, run));
            for (variable, value) in step["env"].as_mapping().into_iter().flatten() {
                let variable = variable.as_str().unwrap_or("");
                if let Some(index) = variable.strip_prefix("CIGEN_PLANNED_") {
                    let read = value.as_str().unwrap_or("");
                    planned.insert(index.parse::<usize>().unwrap(), read.to_string());
                }
            }
        }
        if let (Some(name), Some(id)) = (step["name"].as_str(), step["id"].as_str())
            && let (Some(job), Some(index)) =
                (name.strip_prefix("Look up "), id.strip_prefix("lookup_"))
        {
            let index: usize = index.parse().map_err(|_| format!("step id `{id}`"))?;
            let key = step["with"]["key"].as_str().unwrap_or("");
            let read: Vec<&str> = HASH_READ
                .captures_iter(key)
                .map(|found| found.get(1).unwrap().as_str())
                .collect();
            if read.is_empty() || read.iter().any(|read| read.parse() != Ok(index)) {
                return Err(format!(
                    "`{name}` (lookup_{index}) looks up another job's hash: {key}"
                ));
            }
            lookups.insert(job.to_string(), index);
        }
    }
    if hashes.is_empty() {
        return Err("the plan job hashes no job".into());
    }
    if decided != hashes {
        return Err(format!(
            "the decide step numbers the jobs {decided:?}, the hashes step {hashes:?}"
        ));
    }
    for (job, index) in &hits {
        if hashes.get(job) != Some(index) {
            return Err(format!(
                "`--hit {job}=$CIGEN_PLANNED_{index}`, but `{job}` is {:?}",
                hashes.get(job)
            ));
        }
    }
    for (job, index) in &lookups {
        if hashes.get(job) != Some(index) {
            return Err(format!(
                "`Look up {job}` is lookup_{index}, but `{job}` is {:?}",
                hashes.get(job)
            ));
        }
    }
    for (index, read) in &planned {
        if !read.contains(&format!("steps.lookup_{index}."))
            && !read.is_empty()
            && read.contains("lookup_")
        {
            return Err(format!("CIGEN_PLANNED_{index} reads {read}"));
        }
    }
    // The plan job's own outputs: `<prefix>_<n>` reads only step outputs of index `n`.
    for (output, value) in plan["outputs"].as_mapping().into_iter().flatten() {
        let output = output.as_str().unwrap_or("");
        let value = value.as_str().unwrap_or("");
        let Some((_, index)) = output.rsplit_once('_') else {
            continue;
        };
        if index.parse::<usize>().is_err() {
            continue;
        }
        for found in INDEXED_READ.captures_iter(value) {
            if &found[1] != index {
                return Err(format!("the plan's output `{output}` reads {value}"));
            }
        }
    }
    Ok(hashes)
}

/// Every job `job` needs, directly or through other jobs.
fn needed(jobs: &serde_yaml::Mapping, job: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut queue = vec![job.to_string()];
    while let Some(next) = queue.pop() {
        let needs = &jobs[next.as_str()]["needs"];
        let list: Vec<String> = match needs {
            Value::String(one) => vec![one.clone()],
            Value::Sequence(many) => many
                .iter()
                .filter_map(|n| n.as_str().map(String::from))
                .collect(),
            _ => Vec::new(),
        };
        for need in list {
            if found.insert(need.clone()) {
                queue.push(need);
            }
        }
    }
    found
}

/// Checks `workflow`, a generated workflow with a plan job (`label` names it in errors).
pub fn check(label: &str, workflow: &str) -> Result<(), String> {
    let parsed: Value =
        serde_yaml::from_str(workflow).map_err(|error| format!("{label}: {error}"))?;
    let jobs = parsed["jobs"]
        .as_mapping()
        .ok_or(format!("{label}: no jobs"))?;
    let keys = numbering(&jobs[PLAN_JOB]).map_err(|error| format!("{label}: {error}"))?;
    let job_of: BTreeMap<usize, &str> = keys
        .iter()
        .map(|(job, index)| (*index, job.as_str()))
        .collect();
    let name = |index: &usize| job_of.get(index).copied().unwrap_or("no job");
    for (id, job) in jobs {
        let id = id.as_str().unwrap_or("");
        if id == PLAN_JOB {
            continue;
        }
        // A stand-in (`cigen_skipped_<job>`) runs on its job's decision.
        let own = keys.get(id.strip_prefix("cigen_skipped_").unwrap_or(id));
        let mut allowed: BTreeSet<usize> = needed(jobs, id)
            .iter()
            .filter_map(|need| keys.get(need).copied())
            .collect();
        allowed.extend(own);
        let mut found = Vec::new();
        strings(job, format!("jobs.{id}"), &mut found);
        for (path, text) in &found {
            for index in indexes(text) {
                if !allowed.contains(&index) {
                    return Err(format!(
                        "{label}: `{path}` reads index {index} (`{}`), which is neither `{id}` nor a job it needs: {text}",
                        name(&index)
                    ));
                }
            }
        }
        if let Some(own) = own {
            let condition = job["if"].as_str().unwrap_or("");
            if !condition.contains(&format!("outputs.plan_{own} ")) {
                return Err(format!(
                    "{label}: `{id}` (index {own}) doesn't read plan_{own}: {condition}"
                ));
            }
        }
        for step in job["steps"].as_sequence().into_iter().flatten() {
            // The job's own hash inputs and the hash it expects are its own.
            for (variable, value) in step["env"].as_mapping().into_iter().flatten() {
                let variable = variable.as_str().unwrap_or("");
                let value = value.as_str().unwrap_or("");
                let own_input = matches!(
                    variable,
                    "CIGEN_EXPECT"
                        | "CIGEN_NODE_RELEASES"
                        | "CIGEN_RUST_CHANNELS"
                        | "CIGEN_ACTION_REFS"
                        | "CIGEN_COMMAND_OUTPUTS"
                );
                if own_input
                    && let Some(own) = own
                    && indexes(value).iter().any(|index| index != own)
                {
                    return Err(format!(
                        "{label}: `{id}`'s {variable} reads another job's output: {value}"
                    ));
                }
                // The gate: each recorded job's line reads that job's hash, and decisions only
                // of the jobs the line names.
                if variable.starts_with("CIGEN_HASH_") {
                    let names = named(value);
                    let Some(recorded) = names.first() else {
                        continue;
                    };
                    for index in indexes(value) {
                        let records = RECORD_READ
                            .captures_iter(value)
                            .any(|found| found[1].parse() == Ok(index));
                        let ok = if records {
                            keys.get(recorded) == Some(&index)
                        } else {
                            names.iter().any(|named| keys.get(named) == Some(&index))
                        };
                        if !ok {
                            return Err(format!(
                                "{label}: the gate's {variable} records `{recorded}` but reads index {index} (`{}`): {value}",
                                name(&index)
                            ));
                        }
                    }
                }
            }
            // A producer's outputs: the step that gets them reads only the producer's index.
            let producer = step["with"]["producer"]
                .as_str()
                .map(String::from)
                .or_else(|| {
                    let step_name = step["name"].as_str()?;
                    let (_, rest) = step_name.split_once(' ')?;
                    rest.strip_suffix("'s outputs").map(String::from)
                });
            if let Some(producer) = producer
                && let Some(key) = keys.get(&producer)
            {
                let mut found = Vec::new();
                strings(step, String::new(), &mut found);
                for (_, text) in found {
                    if indexes(text).iter().any(|index| index != key) {
                        return Err(format!(
                            "{label}: `{id}` gets `{producer}`'s outputs with another job's: {text}"
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}
