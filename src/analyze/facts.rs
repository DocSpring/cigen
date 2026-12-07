//! The facts rules read: each GitHub workflow, job and step as plain JSON, every scalar a
//! string, so a rule's CEL needs no type juggling (`job.timeout_minutes == ""`). Built from
//! `serde_yaml` for the values and [`super::positions`] for where each node is.

use super::positions::{self, Node, Seg};
use anyhow::{Context, Result};
use serde_json::{Map, Value as Json, json};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// A workflow file: its text, where each node is, and its facts.
pub struct Workflow {
    pub file: String,
    pub text: String,
    pub nodes: BTreeMap<Vec<Seg>, Node>,
    pub facts: Json,
    pub jobs: Vec<Job>,
}

pub struct Job {
    pub id: String,
    pub facts: Json,
    pub steps: Vec<Json>,
}

/// A workflow file cigen couldn't read, and why: GitHub can't either, or cigen's position
/// parser is stricter than GitHub's.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Unreadable {
    pub file: String,
    pub error: String,
}

/// The repository's facts (`repo`), its workflows sorted by file, and those it couldn't read.
pub fn read(root: &Path) -> Result<(Json, Vec<Workflow>, Vec<Unreadable>)> {
    let files: Vec<String> = crate::pathspec::files_under(root, Path::new(""))?
        .iter()
        .map(|path| crate::pathspec::slash(path))
        .collect();
    let mut workflows = Vec::new();
    let mut unreadable = Vec::new();
    for file in &files {
        let in_dir = file.starts_with(".github/workflows/") && !file[18..].contains('/');
        if in_dir && (file.ends_with(".yml") || file.ends_with(".yaml")) {
            let text = std::fs::read_to_string(root.join(file))
                .with_context(|| format!("reading {file}"))?;
            match workflow(file, text) {
                Ok(workflow) => workflows.push(workflow),
                Err(error) => unreadable.push(Unreadable {
                    file: file.clone(),
                    error: format!("{error:#}"),
                }),
            }
        }
    }
    let repo = json!({ "files": files, "node_package_manager": node_package_manager(root) });
    Ok((repo, workflows, unreadable))
}

fn workflow(file: &str, text: String) -> Result<Workflow> {
    let value: Value = serde_yaml::from_str(&text).with_context(|| format!("parsing {file}"))?;
    // saphyr is stricter than GitHub's parser in a few layouts (a flow sequence's `]` at its
    // key's indent): then the facts stand, but findings have no line and cigen places no edit.
    let nodes = positions::index(&text).unwrap_or_default();
    let events: Vec<String> = match value.get("on") {
        Some(Value::String(event)) => vec![event.clone()],
        Some(Value::Sequence(events)) => events.iter().map(scalar).collect(),
        Some(Value::Mapping(events)) => events.keys().map(scalar).collect(),
        _ => Vec::new(),
    };
    let concurrency = value.get("concurrency");
    let mut jobs = Vec::new();
    if let Some(Value::Mapping(mapping)) = value.get("jobs") {
        for (id, job) in mapping {
            jobs.push(job_facts(&scalar(id), job, &text, &nodes));
        }
    }
    let facts = json!({
        "file": file,
        "name": value.get("name").map(scalar).unwrap_or_default(),
        "events": events,
        "concurrency": concurrency.map(scalar).unwrap_or_default(),
        "cancel_in_progress": concurrency
            .and_then(|c| c.get("cancel-in-progress"))
            .map(scalar)
            .unwrap_or_default(),
        "jobs_with_concurrency": jobs.iter().filter(|job| job.facts["concurrency"] != "").count(),
    });
    Ok(Workflow {
        file: file.to_string(),
        text,
        nodes,
        facts,
        jobs,
    })
}

fn job_facts(id: &str, job: &Value, text: &str, nodes: &BTreeMap<Vec<Seg>, Node>) -> Job {
    let get = |key: &str| job.get(key).map(scalar).unwrap_or_default();
    let strategy = job.get("strategy");
    let steps: Vec<Json> = match job.get("steps") {
        Some(Value::Sequence(steps)) => steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let path = [
                    Seg::Key("jobs".into()),
                    Seg::Key(id.into()),
                    Seg::Key("steps".into()),
                    Seg::Index(index),
                ];
                let mut facts = step_facts(index, step);
                let comments = comments(text, nodes.get(path.as_slice()));
                facts["ref_major"] = Json::from(ref_major(
                    facts["ref"].as_str().unwrap_or_default(),
                    &comments,
                ));
                facts["comments"] = Json::String(comments);
                facts
            })
            .collect(),
        _ => Vec::new(),
    };
    let run_text = steps
        .iter()
        .filter_map(|step| step["run"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let facts = json!({
        "id": id,
        "name": get("name"),
        "runs_on": get("runs-on"),
        "uses": get("uses"),
        "concurrency": get("concurrency"),
        "timeout_minutes": get("timeout-minutes"),
        "matrix": strategy.and_then(|s| s.get("matrix")).is_some(),
        "fail_fast": strategy.and_then(|s| s.get("fail-fast")).map(scalar).unwrap_or_default(),
        "run_text": run_text,
        "actions": steps.iter().filter_map(|step| step["action"].as_str()).filter(|a| !a.is_empty()).collect::<Vec<_>>(),
        // Every step's `uses:`, local actions (`./…`) included.
        "step_uses": steps.iter().filter_map(|step| step["uses"].as_str()).filter(|u| !u.is_empty()).collect::<Vec<_>>(),
    });
    Job {
        id: id.to_string(),
        facts,
        steps,
    }
}

fn step_facts(index: usize, step: &Value) -> Json {
    let uses = step.get("uses").map(scalar).unwrap_or_default();
    let (name, reference) = uses.split_once('@').unwrap_or((uses.as_str(), ""));
    let local = uses.starts_with("./") || uses.starts_with("docker://");
    // `owner/repo`, lowercased, for an action in another repository.
    let action = if local || uses.is_empty() {
        String::new()
    } else {
        name.split('/')
            .take(2)
            .collect::<Vec<_>>()
            .join("/")
            .to_lowercase()
    };
    let mut with = Map::new();
    if let Some(Value::Mapping(mapping)) = step.get("with") {
        for (key, value) in mapping {
            with.insert(scalar(key), Json::String(scalar(value)));
        }
    }
    json!({
        "index": index,
        "name": step.get("name").map(scalar).unwrap_or_default(),
        "uses": uses,
        "action": action,
        "ref": reference,
        "local": local,
        "with": with,
        "run": step.get("run").map(scalar).unwrap_or_default(),
    })
}

/// The package manager the root `package.json` names (`packageManager`, or
/// `devEngines.packageManager.name`), such as `npm@11.0.0`; empty when it names none.
fn node_package_manager(root: &Path) -> String {
    let Ok(text) = std::fs::read_to_string(root.join("package.json")) else {
        return String::new();
    };
    let Ok(manifest) = serde_json::from_str::<Json>(&text) else {
        return String::new();
    };
    manifest["packageManager"]
        .as_str()
        .or_else(|| manifest["devEngines"]["packageManager"]["name"].as_str())
        .unwrap_or_default()
        .to_string()
}

/// The major version a step's ref names (`v4` → 4, `v4.2.1` → 4), or what a `# v4` comment
/// beside a commit says; 0 when neither says.
fn ref_major(reference: &str, comments: &str) -> i64 {
    let parse = |text: &str| -> Option<i64> {
        let digits: String = text
            .trim()
            .trim_start_matches('v')
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok()
    };
    parse(reference)
        .or_else(|| {
            comments
                .split_whitespace()
                .find_map(|word| word.starts_with('v').then(|| parse(word)).flatten())
        })
        .unwrap_or(0)
}

/// The `#` comments on a step's lines, joined: often why a step is the way it is ("full history
/// is needed for …"), which a rule can respect.
fn comments(text: &str, node: Option<&Node>) -> String {
    let Some(node) = node else {
        return String::new();
    };
    let mut found = Vec::new();
    for line in text
        .lines()
        .skip(node.key_line - 1)
        .take(node.end_line.saturating_sub(node.key_line) + 1)
    {
        // A `#` after a space (or starting the line) starts a comment; inside a quoted value it
        // may not, which only adds text a rule matches against.
        if let Some(at) = line.find(" #").map(|at| at + 1).or_else(|| {
            line.trim_start()
                .starts_with('#')
                .then(|| line.find('#').unwrap_or(0))
        }) {
            found.push(line[at + 1..].trim());
        }
    }
    found.join("\n")
}

/// A value as one string: a scalar's text, anything else as compact YAML.
fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Null => String::new(),
        other => serde_yaml::to_string(other)
            .map(|text| text.trim_end().to_string())
            .unwrap_or_default(),
    }
}
