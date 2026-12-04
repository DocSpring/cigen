//! Which pipeline values (`<< pipeline.parameters.suite >>`, `<< pipeline.git.branch >>`) each
//! job uses. CircleCI fills them in when it compiles the config, so the same files can run
//! differently from one pipeline to the next. Each value a job uses goes into its hash
//! (`cigen hash --pipeline-value`, mixed into that job's own digest), so a pass with one value
//! never skips a run with another, and a job that needs it changes with it.
//!
//! What the scanner reads is what the provider generates for the job: its settings (images,
//! services, environment, resource class and the rest), its workflow entry, its steps and their
//! conditions, the checkout command and every command it reaches. A job it can't vouch for
//! always runs, and so does every job that needs one (it may use what that job made):
//!
//! - one using `pipeline.id` or `pipeline.number`, which differ in every pipeline, or a tag it
//!   can't read as a plain name;
//! - one running an orb's command (`node/install`), whose own steps aren't in the config, unless
//!   the orb is listed in `circleci: { orbs_without_pipeline_values: [...] }` and pinned.

use crate::commands::build_commands_map;
use crate::context::CircleciContext;
use crate::job::{build_checkout_invocation, job_settings};
use crate::job_keys::workflow_entry_keys;
use crate::options::PinnedOrbs;
use crate::steps::convert_steps_list;
use anyhow::Result;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Values that differ in every pipeline: a hash holding one never matches.
const PER_PIPELINE: &[&str] = &["pipeline.id", "pipeline.number"];

/// What the scanner found for the whole config.
#[derive(Debug, Default)]
pub(crate) struct PipelineUses {
    /// Jobs (by id) that always run, and every job that needs one.
    pub(crate) always_runs: BTreeSet<String>,
    /// The values each job uses itself, by config id.
    own: BTreeMap<String, BTreeSet<String>>,
    /// Each job's needs, by config id.
    needs: BTreeMap<String, BTreeSet<String>>,
}

impl PipelineUses {
    /// The `(config id, value)` pairs hashing `config_ids` mixes in: the values each uses and
    /// those of every job it needs, transitively, since a needed job's digest carries its own.
    pub(crate) fn hashed(&self, config_ids: &[&str]) -> BTreeSet<(String, String)> {
        let mut seen = BTreeSet::new();
        let mut stack: Vec<String> = config_ids.iter().map(|id| id.to_string()).collect();
        let mut pairs = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            for name in self.own.get(&id).into_iter().flatten() {
                pairs.insert((id.clone(), name.clone()));
            }
            stack.extend(self.needs.get(&id).into_iter().flatten().cloned());
        }
        pairs
    }
}

/// What one piece of config uses.
#[derive(Debug, Default, Clone)]
struct Scan {
    names: BTreeSet<String>,
    /// Why it can't be planned, if it can't.
    opaque: Option<String>,
}

impl Scan {
    fn add(&mut self, other: &Scan) {
        self.names.extend(other.names.iter().cloned());
        if self.opaque.is_none() {
            self.opaque.clone_from(&other.opaque);
        }
    }
}

pub(crate) fn scan_jobs(context: &CircleciContext) -> Result<PipelineUses> {
    let commands = build_commands_map(context)?;
    let orbs = &context.orbs_without_pipeline_values;
    // A command uses what its text and its steps use, and what the commands it runs use.
    let mut scans: BTreeMap<String, Scan> = BTreeMap::new();
    for (name, body) in &commands {
        if let Some(name) = name.as_str() {
            let mut scan = scan_value(body);
            scan.add(&scan_orb_steps(body, &commands, orbs));
            scans.insert(name.to_string(), scan);
        }
    }
    loop {
        let mut changed = false;
        for (name, body) in &commands {
            let Some(name) = name.as_str() else { continue };
            let mut scan = scans[name].clone();
            for invoked in invoked(body) {
                if invoked != name
                    && let Some(inner) = scans.get(&invoked)
                {
                    scan.add(inner);
                }
            }
            if scan.names != scans[name].names || scan.opaque != scans[name].opaque {
                scans.insert(name.to_string(), scan);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let checkout = scan_value(&build_checkout_invocation(&context.checkout));
    let config_ids: BTreeMap<&str, &str> = context
        .schema
        .jobs
        .iter()
        .map(|job| (job.id.as_str(), job.config_id.as_str()))
        .collect();
    let mut uses = PipelineUses::default();
    for job in &context.schema.jobs {
        let steps = Value::Sequence(convert_steps_list(&job.steps)?);
        let mut scan = checkout.clone();
        scan.add(&scan_value(&Value::Mapping(job_settings(job, context)?)));
        scan.add(&scan_value(&Value::Mapping(workflow_entry_keys(job)?)));
        scan.add(&scan_value(&steps));
        scan.add(&scan_orb_steps(&steps, &commands, orbs));
        for invoked in invoked(&steps) {
            if let Some(inner) = scans.get(&invoked) {
                scan.add(inner);
            }
        }
        if scan.opaque.is_some() {
            uses.always_runs.insert(job.id.clone());
        }
        uses.own
            .entry(job.config_id.clone())
            .or_default()
            .extend(scan.names);
        uses.needs.entry(job.config_id.clone()).or_default().extend(
            job.needs
                .iter()
                .map(|need| config_ids.get(need.as_str()).copied().unwrap_or(need))
                .map(str::to_string),
        );
    }
    // A job that needs one that always runs may use what it made: a file, an image.
    loop {
        let before = uses.always_runs.len();
        for job in &context.schema.jobs {
            if !uses.always_runs.contains(&job.id)
                && job.needs.iter().any(|need| uses.always_runs.contains(need))
            {
                uses.always_runs.insert(job.id.clone());
            }
        }
        if uses.always_runs.len() == before {
            break;
        }
    }
    Ok(uses)
}

fn scan_value(value: &Value) -> Scan {
    let mut scan = Scan::default();
    collect_tags(value, &mut scan);
    scan
}

fn collect_tags(value: &Value, scan: &mut Scan) {
    match value {
        Value::String(text) => scan_text(text, scan),
        Value::Sequence(items) => items.iter().for_each(|item| collect_tags(item, scan)),
        Value::Mapping(map) => map.iter().for_each(|(k, v)| {
            collect_tags(k, scan);
            collect_tags(v, scan);
        }),
        Value::Tagged(tagged) => collect_tags(&tagged.value, scan),
        _ => {}
    }
}

/// Each `<< pipeline.… >>` tag in `text` (spaces after `<<` allowed; `\<<` is a literal `<<`).
fn scan_text(text: &str, scan: &mut Scan) {
    for (at, _) in text.match_indices("<<") {
        if text[..at].ends_with('\\') {
            continue;
        }
        let after = text[at + 2..].trim_start();
        if !after.starts_with("pipeline.") {
            continue;
        }
        let name = after.split(">>").next().unwrap_or_default().trim();
        let plain = after.contains(">>")
            && name
                .strip_prefix("pipeline.")
                .is_some_and(|rest| !rest.is_empty())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if !plain {
            scan.opaque
                .get_or_insert_with(|| format!("a pipeline tag cigen can't read (`<< {name}`)"));
        } else if PER_PIPELINE.contains(&name) {
            scan.opaque
                .get_or_insert_with(|| format!("`{name}`, which differs in every pipeline"));
        } else {
            scan.names.insert(name.to_string());
        }
    }
}

/// Orb steps in `value` (a command body or a list of steps): a step named `<orb>/<command>`
/// that isn't one of the config's commands. Its own steps aren't in the config, so it's opaque
/// unless the orb is pinned and listed as reading no pipeline values.
fn scan_orb_steps(value: &Value, commands: &Mapping, orbs: &PinnedOrbs) -> Scan {
    let mut scan = Scan::default();
    let steps = match value {
        Value::Mapping(map) => map.get("steps").cloned().unwrap_or(Value::Null),
        other => other.clone(),
    };
    for name in step_names(&steps) {
        let Some((orb, _)) = name.split_once('/') else {
            continue;
        };
        if commands.contains_key(name.as_str()) || orbs.contains(orb) {
            continue;
        }
        scan.opaque.get_or_insert_with(|| {
            format!("the orb step `{name}`, whose steps aren't in the config")
        });
    }
    scan
}

/// The names of the steps in a list of steps, including those inside `when` and `unless`.
fn step_names(steps: &Value) -> Vec<String> {
    let mut names = Vec::new();
    let Value::Sequence(items) = steps else {
        return names;
    };
    for item in items {
        match item {
            Value::String(name) => names.push(name.clone()),
            Value::Mapping(map) => {
                for (key, body) in map {
                    let Some(key) = key.as_str() else { continue };
                    names.push(key.to_string());
                    if (key == "when" || key == "unless")
                        && let Some(inner) = body.get("steps")
                    {
                        names.extend(step_names(inner));
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// The names of the steps in `value` that could be commands: every step given by name. Over-
/// counts (any string or key), which only matters for names of commands.
fn invoked(value: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    collect(value, &mut names);
    names
}

fn collect(value: &Value, names: &mut BTreeSet<String>) {
    match value {
        Value::String(name) => {
            names.insert(name.clone());
        }
        Value::Mapping(map) => {
            for (key, inner) in map {
                if let Some(key) = key.as_str() {
                    names.insert(key.to_string());
                }
                collect(inner, names);
            }
        }
        Value::Sequence(items) => items.iter().for_each(|item| collect(item, names)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{Scan, scan_text};

    fn scan(text: &str) -> Scan {
        let mut scan = Scan::default();
        scan_text(text, &mut scan);
        scan
    }

    #[test]
    fn finds_pipeline_tags_and_refuses_what_it_cant_vouch_for() {
        let found = scan("sh run.sh << pipeline.parameters.suite >> <<pipeline.git.branch>>");
        assert_eq!(
            found.names.into_iter().collect::<Vec<_>>(),
            ["pipeline.git.branch", "pipeline.parameters.suite"]
        );
        assert!(found.opaque.is_none());
        assert!(scan("echo << parameters.x >>").names.is_empty());
        assert!(scan("cat \\<<EOF").opaque.is_none());
        assert!(scan("cat \\<< pipeline.git.branch >>").names.is_empty());
        assert!(scan("echo << pipeline.number >>").opaque.is_some());
        assert!(scan("echo << pipeline.id >>").opaque.is_some());
        assert!(scan("echo << pipeline.parameters.x | y >>").opaque.is_some());
        assert!(scan("echo << pipeline. >>").opaque.is_some());
    }
}
