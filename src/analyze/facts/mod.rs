//! The facts rules read: each GitHub workflow, job and step as plain JSON, every scalar a
//! string, so a rule's CEL needs no type juggling (`job.timeout_minutes == ""`). Built from
//! `serde_yaml` for the values and [`super::positions`] for where each node is.

pub(crate) mod files;
mod local_actions;
mod services;
mod steps;

pub use files::{MAX_BYTES, Unreadable, writable};

use super::positions::{self, Node, Seg};
use anyhow::{Context, Result, bail};
use serde_json::{Value as Json, json};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::Path;
use steps::{job_facts, scalar};

/// A workflow file: its text, where each node is, and its facts.
pub struct Workflow {
    pub file: String,
    pub nodes: BTreeMap<Vec<Seg>, Node>,
    /// False when cigen's position parser couldn't read the file: findings point at line 1 and
    /// carry no edits.
    pub positions: bool,
    /// When the file has cigen's `DO NOT EDIT` header (an edit there is overwritten by the next
    /// `cigen generate`), the config its header names, or None when it names none cigen keeps.
    pub generated_by_cigen: Option<Option<String>>,
    /// The text as edits see it: cut at its jobs where that's safe, so each finding's edits are
    /// checked on its job alone ([`super::edits::Text`]).
    pub editable: super::edits::Text,
    pub facts: Json,
    pub jobs: Vec<Job>,
}

pub struct Job {
    pub id: String,
    pub facts: Json,
    pub steps: Vec<Json>,
}

/// What [`read`] found.
pub struct Read {
    /// The repository's facts (`repo`).
    pub repo: Json,
    /// The workflow files it read.
    pub files: Vec<String>,
    /// Its workflows, sorted by file.
    pub workflows: Vec<Workflow>,
    pub unreadable: Vec<Unreadable>,
}

pub fn read(root: &Path) -> Result<Read> {
    let tracked: Vec<String> = crate::pathspec::files_under(root, Path::new(""))?
        .iter()
        .map(|path| crate::pathspec::slash(path))
        .collect();
    let (texts, mut unreadable) = files::workflow_texts(root)?;
    let mut workflows = Vec::new();
    let read: Vec<String> = texts.iter().map(|(file, _)| file.clone()).collect();
    for (file, text) in texts {
        match workflow(&file, text) {
            Ok(mut workflow) => {
                // What the local composite actions each job uses do in their own steps.
                for job in &mut workflow.jobs {
                    let uses: Vec<&str> = job.facts["step_uses"]
                        .as_array()
                        .map(|uses| uses.iter().filter_map(Json::as_str).collect())
                        .unwrap_or_default();
                    let (steps, unread) = local_actions::local_actions(root, &uses);
                    job.facts["local_action_steps"] = Json::Array(steps);
                    job.facts["local_actions_unread"] = json!(unread);
                }
                workflows.push(workflow);
            }
            Err(error) => unreadable.push(Unreadable {
                error: format!("{error:#}"),
                file,
            }),
        }
    }
    unreadable.sort_by(|a, b| a.file.cmp(&b.file));
    // Lockfiles at the root, as setup actions look for them, and whether any `requirements.txt`
    // exists (setup-python's default `**/requirements.txt`).
    let root_files: Vec<&str> = tracked
        .iter()
        .map(String::as_str)
        .filter(|file| !file.contains('/'))
        .collect();
    let requirements = tracked
        .iter()
        .any(|file| file == "requirements.txt" || file.ends_with("/requirements.txt"));
    let repo = json!({
        "root_files": root_files,
        "has_requirements_txt": requirements,
        "node_package_manager": steps::node_package_manager(root),
    });
    Ok(Read {
        repo,
        files: read,
        workflows,
        unreadable,
    })
}

/// Whether `id` is a job id GitHub accepts: a letter or `_`, then letters, digits, `-` and `_`.
fn valid_job_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Whether a header's `# Source:` value looks like a config path cigen writes (`.cigen`,
/// `config/ci/cigen.yml`): relative, no `..`, no `.git` (in any case: git's own files, hooks
/// included), no part starting with `-` (an option to whatever it's passed to), path
/// characters only, at most 255 bytes. It's the repository's text, and prompts point agents at
/// it, so anything else is no config at all.
fn config_path(source: &str) -> bool {
    !source.is_empty()
        && source.len() <= 255
        && !source.starts_with('/')
        && source.split('/').all(|part| {
            !part.is_empty()
                && part != ".."
                && !part.eq_ignore_ascii_case(".git")
                && !part.starts_with('-')
        })
        && source
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

fn workflow(file: &str, text: String) -> Result<Workflow> {
    let value: Value = serde_yaml::from_str(&text).with_context(|| format!("parsing {file}"))?;
    // saphyr is stricter than GitHub's parser in a few layouts (a flow sequence's `]` at its
    // key's indent): then the facts stand, but findings have no line and cigen places no edit.
    let parsed = positions::index(&text);
    let positions = parsed.is_ok();
    let nodes = parsed.unwrap_or_default();
    let generated_by_cigen = text
        .starts_with("# DO NOT EDIT - This file is generated by cigen")
        .then(|| {
            // Only the header: the comment lines at the top of the file.
            text.lines()
                .take_while(|line| line.starts_with('#'))
                .find_map(|line| line.strip_prefix("# Source: "))
                .map(str::trim)
                .filter(|source| config_path(source))
                .map(str::to_string)
        });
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
            let id = scalar(id);
            if !valid_job_id(&id) {
                bail!(
                    "job id {id:?} isn't valid: GitHub takes a letter or `_`, then letters, digits, `-` and `_`"
                );
            }
            jobs.push(job_facts(&id, job, &text, &nodes));
        }
    }
    let facts = json!({
        "file": file,
        "name": value.get("name").map(scalar).unwrap_or_default(),
        "events": events,
        // The `types:` its `pull_request` trigger names; empty for GitHub's default ones.
        "pull_request_types": value
            .get("on")
            .and_then(|on| on.get("pull_request"))
            .and_then(|pr| pr.get("types"))
            .and_then(Value::as_sequence)
            .map(|types| types.iter().map(scalar).collect::<Vec<_>>())
            .unwrap_or_default(),
        // The same for `pull_request_target`, which starts a run per push in the same way.
        "pull_request_target_types": value
            .get("on")
            .and_then(|on| on.get("pull_request_target"))
            .and_then(|pr| pr.get("types"))
            .and_then(Value::as_sequence)
            .map(|types| types.iter().map(scalar).collect::<Vec<_>>())
            .unwrap_or_default(),
        "concurrency": concurrency.map(scalar).unwrap_or_default(),
        // How `concurrency:` is written: absent (""), a group as a plain `string`, or a `mapping`
        // (`group:` and `cancel-in-progress:`), which decides the edit that fits.
        "concurrency_form": match concurrency {
            None | Some(Value::Null) => "",
            Some(Value::Mapping(_)) => "mapping",
            Some(_) => "string",
        },
        "cancel_in_progress": concurrency
            .and_then(|c| c.get("cancel-in-progress"))
            .map(scalar)
            .unwrap_or_default(),
        "jobs_with_concurrency": jobs.iter().filter(|job| job.facts["concurrency"] != "").count(),
        // Each job's facts, so a job's rule can compare it with the others.
        "jobs": jobs.iter().map(|job| job.facts.clone()).collect::<Vec<_>>(),
    });
    Ok(Workflow {
        file: file.to_string(),
        editable: super::edits::Text::new(&text),
        nodes,
        positions,
        generated_by_cigen,
        facts,
        jobs,
    })
}
