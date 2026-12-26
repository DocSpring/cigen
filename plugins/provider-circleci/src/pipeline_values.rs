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
//!
//! The values of the variables a job's `label_env:` lists aren't read (#795): they only label
//! what the job makes, so a `<< pipeline.id >>` there leaves the job planned.

use crate::commands::build_commands_map;
use crate::context::CircleciContext;
use crate::job::{build_checkout_invocation, job_settings};
use crate::job_keys::workflow_entry_keys;
use crate::options::PinnedOrbs;
use crate::steps::convert_steps_list;
use anyhow::Result;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

mod tags;

use tags::{Scan, scan_value};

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

pub(crate) fn scan_jobs(context: &CircleciContext) -> Result<PipelineUses> {
    let commands = build_commands_map(context)?;
    let aliases: BTreeSet<String> = context
        .raw_config
        .get("orbs")
        .and_then(Value::as_mapping)
        .into_iter()
        .flatten()
        .filter_map(|(alias, _)| alias.as_str().map(str::to_string))
        .collect();
    let orbs = OrbContext {
        aliases,
        pinned: &context.orbs_without_pipeline_values,
        commands: &commands,
    };
    // A command uses what its text and its steps use, and what the commands it runs use.
    let mut scans: BTreeMap<String, Scan> = BTreeMap::new();
    for (name, body) in &commands {
        if let Some(name) = name.as_str() {
            let mut scan = scan_value(body);
            scan.add(&scan_orb_refs(body, &orbs));
            scan.add(&scan_tag_names(body, false));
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
        let settings = Value::Mapping(without_labels(job_settings(job, context)?, &job.label_env));
        let mut scan = checkout.clone();
        for part in [
            settings.clone(),
            Value::Mapping(workflow_entry_keys(job)?),
            steps.clone(),
        ] {
            scan.add(&scan_value(&part));
            scan.add(&scan_orb_refs(&part, &orbs));
        }
        scan.add(&scan_tag_names(&steps, true));
        scan.add(&scan_tag_names(&settings, false));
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

/// A job's settings without the values of the `environment` variables its `label_env` lists
/// (#795): they only label the job's output, so a pipeline value there (`<< pipeline.id >>`)
/// neither goes into its hash nor makes it always run. The same value anywhere else in the job
/// still counts.
fn without_labels(mut settings: Mapping, labels: &[String]) -> Mapping {
    if let Some(Value::Mapping(environment)) = settings.get_mut("environment") {
        for name in labels {
            environment.remove(name.as_str());
        }
    }
    settings
}

/// Orb references in `value`: any string or key anywhere in it (a step's name, a step parameter
/// holding steps, an executor, a `when` condition) that starts with `<orb>/` for an orb in the
/// config's `orbs:`. The orb's own steps and executors aren't in the config, so whether they use
/// a pipeline value can't be seen: opaque, unless the orb is listed as reading none and pinned.
/// A config command whose name happens to start the same way is the config's own. Over-counts
/// (a `run:` of `node/build.sh` with a `node` orb): that only makes a job run.
fn scan_orb_refs(value: &Value, context: &OrbContext) -> Scan {
    let mut scan = Scan::default();
    walk_strings(value, &mut |text| {
        if scan.opaque.is_some() {
            return;
        }
        let Some((orb, _)) = text.split_once('/') else {
            return;
        };
        if context.aliases.contains(orb)
            && !context.pinned.contains(orb)
            && !context.commands.contains_key(text)
        {
            scan.opaque = Some(format!(
                "`{text}` from the orb `{orb}`, whose steps and executors aren't in the config"
            ));
        }
    });
    scan
}

/// A pipeline tag that names a step (a bare step, or a step's key) or an executor: which orb
/// step, orb executor or config command runs is then picked per pipeline, and what that one
/// reads can't be seen. Opaque whether or not the config has orbs, since a config command named
/// this way isn't scanned either. `steps` says `value` is itself a list of steps.
fn scan_tag_names(value: &Value, steps: bool) -> Scan {
    let mut scan = Scan::default();
    walk_names(value, steps, &mut |text| {
        let tags = scan_value(&Value::String(text.to_string()));
        if scan.opaque.is_none() && (!tags.names.is_empty() || tags.opaque.is_some()) {
            scan.opaque = Some(format!(
                "`{text}`, a pipeline value that picks the step or executor"
            ));
        }
    });
    scan
}

/// CircleCI's own steps: their parameters never name a step.
const BUILT_IN_STEPS: &[&str] = &[
    "add_ssh_keys",
    "attach_workspace",
    "checkout",
    "deploy",
    "persist_to_workspace",
    "restore_cache",
    "run",
    "save_cache",
    "setup_remote_docker",
    "store_artifacts",
    "store_test_results",
    "unless",
    "when",
];

/// Calls `flag` with every step name (in `steps:` lists), executor name, and string anywhere in
/// the parameters of a step that isn't built in: a command or orb step can pass any parameter on
/// as a step or executor name.
fn walk_names(value: &Value, steps: bool, flag: &mut dyn FnMut(&str)) {
    match value {
        Value::String(text) if steps => flag(text),
        Value::Sequence(items) => items.iter().for_each(|item| walk_names(item, steps, flag)),
        Value::Mapping(map) => {
            for (key, inner) in map {
                let name = key.as_str().unwrap_or_default();
                if steps {
                    if let Value::String(name) = key {
                        flag(name);
                    }
                    if !BUILT_IN_STEPS.contains(&name) {
                        walk_strings(inner, flag);
                        continue;
                    }
                }
                match (name, inner) {
                    // A parameter typed `executor` or `steps` names what runs: its default too.
                    ("parameters", Value::Mapping(parameters)) => {
                        for parameter in parameters.values() {
                            if matches!(
                                parameter.get("type").and_then(Value::as_str),
                                Some("executor" | "steps")
                            ) && let Some(default) = parameter.get("default")
                            {
                                walk_strings(default, flag);
                            }
                        }
                    }
                    ("executor", Value::String(executor)) => flag(executor),
                    ("executor", Value::Mapping(executor)) => {
                        if let Some(Value::String(executor)) = executor.get("name") {
                            flag(executor);
                        }
                    }
                    _ => {}
                }
                walk_names(inner, name == "steps", flag);
            }
        }
        Value::Tagged(tagged) => walk_names(&tagged.value, steps, flag),
        _ => {}
    }
}

/// What `scan_orb_refs` needs: the orbs in `orbs:`, those listed and pinned, and the config's
/// own commands.
struct OrbContext<'a> {
    aliases: BTreeSet<String>,
    pinned: &'a PinnedOrbs,
    commands: &'a Mapping,
}

fn walk_strings(value: &Value, visit: &mut dyn FnMut(&str)) {
    match value {
        Value::String(text) => visit(text),
        Value::Sequence(items) => items.iter().for_each(|item| walk_strings(item, visit)),
        Value::Mapping(map) => map.iter().for_each(|(key, inner)| {
            walk_strings(key, visit);
            walk_strings(inner, visit);
        }),
        Value::Tagged(tagged) => walk_strings(&tagged.value, visit),
        _ => {}
    }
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
