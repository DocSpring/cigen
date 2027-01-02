//! A CircleCI job's contexts that depend on the kind of pipeline (#1119). An entry of
//! `circleci: { context }` may be `{ name, when, trust }`: `when:` takes the keys of a job's
//! `triggers:` and, like them, may only narrow the workflow's. The loader leaves every entry's
//! name in the block, so `.circleci/main.yml`'s workflow entry lists them all, and moves the
//! entries with `when:` to `Job::pipeline_contexts`. The setup job's plan removes from the entry
//! each one this pipeline doesn't take, and writes the ones it kept into the job's own
//! `environment` as `CIGEN_PIPELINE_CONTEXTS` (`commands::plan_circleci::contexts`), which the
//! job's hash step reads. A job's `environment` wins over a context's variables on CircleCI, so
//! no context can change that value; the config itself may not set it either.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, JobTriggers, PipelineContext};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// The variable the plan writes the chosen contexts into.
pub const VARIABLE: &str = "CIGEN_PIPELINE_CONTEXTS";

const KEYS: &[&str] = &["name", "when", "trust"];

/// Moves each job's context entries with `when:` to `Job::pipeline_contexts`, leaving their
/// names in the block, and checks them.
pub fn lower(config: &mut CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let names: Vec<String> = config.jobs.keys().cloned().collect();
    for name in names {
        let job = &config.jobs[&name];
        let workflow_name = job.workflow.clone().unwrap_or_default();
        let id = job.config_id.clone().unwrap_or_else(|| name.clone());
        let path = |index: usize, key: &str| -> Vec<String> {
            let mut path: Vec<String> = [
                "workflows",
                &workflow_name,
                "jobs",
                &id,
                "circleci",
                "context",
            ]
            .iter()
            .map(|part| part.to_string())
            .collect();
            path.push(index.to_string());
            if !key.is_empty() {
                path.push(key.to_string());
            }
            path
        };
        let error = |index: usize, key: &str, message: String, fix: &str| {
            ConfigError::new(ErrorCode::InvalidValue, message)
                .at(&path(index, key))
                .suggest(fix)
        };
        let Some(Value::Sequence(entries)) = job
            .circleci
            .as_ref()
            .and_then(|block| block.get("context"))
            .cloned()
        else {
            continue;
        };
        let workflow = config
            .workflows
            .get(&workflow_name)
            .and_then(|workflow| workflow.triggers.clone());
        let mut plain = Vec::new();
        let mut conditional = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let Value::Mapping(entry) = entry else {
                plain.push(entry.clone());
                continue;
            };
            match parse(&name, entry) {
                Err((key, message, fix)) => errors.push(error(index, key, message, &fix)),
                Ok(context) => {
                    plain.push(Value::String(context.name.clone()));
                    let Some(when) = context.when else {
                        continue;
                    };
                    let Some(workflow) = &workflow else {
                        errors.push(error(
                            index,
                            "when",
                            format!("job `{name}`'s context `{}` has `when:`, but its workflow `{workflow_name}` has no `triggers:` for it to narrow", context.name),
                            "Give the workflow `triggers:` naming every pipeline it runs in, then name some of them in the context's `when:`.",
                        ));
                        continue;
                    };
                    let narrowing = |key: &str, message: String, fix: &str| {
                        let key = if key.is_empty() {
                            "when".to_string()
                        } else {
                            format!("when.{key}")
                        };
                        let mut at = path(index, "");
                        at.extend(key.split('.').map(str::to_string));
                        ConfigError::new(
                            ErrorCode::InvalidTriggers,
                            format!("context `{}`: {message}", context.name),
                        )
                        .at(&at)
                        .suggest(fix)
                    };
                    errors.extend(super::job_triggers::narrows(
                        &name, &when, workflow, &narrowing,
                    ));
                    conditional.push(PipelineContext {
                        name: context.name,
                        when,
                        trust: context.trust,
                    });
                }
            }
        }
        let job = config.jobs.get_mut(&name).expect("the job");
        // An approval's workflow entry holds only `type` and `requires`: the provider writes no
        // context for it, and the plan has no context list to edit (#1131).
        if crate::skip_flow::is_approval(job) && !conditional.is_empty() {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("job `{name}` is an approval, which takes no contexts, but it has a context with `when:`"),
                )
                .at(&path(0, "").into_iter().take(6).collect::<Vec<_>>())
                .suggest("Remove the context from the approval, and give it to the jobs behind the approval that use it."),
            );
        }
        if job.matrix.is_some() && !conditional.is_empty() {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("job `{name}` has `matrix:` and a context with `when:`, which cigen can't plan yet"),
                )
                .at(&path(0, "").into_iter().take(6).collect::<Vec<_>>())
                .suggest("Write each instance as a job of its own, or attach the context in every pipeline (a plain name)."),
            );
        }
        if let Some(block) = job.circleci.as_mut() {
            block.insert("context".into(), Value::Sequence(plain));
        }
        job.pipeline_contexts = conditional;
    }
    errors.extend(sets_variable(config));
    errors
}

/// One entry, as written.
struct Parsed {
    name: String,
    when: Option<JobTriggers>,
    trust: Option<String>,
}

/// `{ name, when, trust }`, or the key it's wrong at, what's wrong and the fix.
fn parse(job: &str, entry: &Mapping) -> Result<Parsed, (&'static str, String, String)> {
    for key in entry.keys() {
        let key = key.as_str().unwrap_or_default();
        if !KEYS.contains(&key) {
            return Err((
                "",
                format!("job `{job}`'s context entry has an unknown key `{key}`"),
                "A context entry takes `name`, `when` and `trust`.".to_string(),
            ));
        }
    }
    let name = match entry.get("name") {
        Some(Value::String(name)) if !name.trim().is_empty() => name.clone(),
        _ => {
            return Err((
                "name",
                format!(
                    "job `{job}`'s context entry needs a `name`: the context's, as CircleCI knows it"
                ),
                "Write `name: <context>`.".to_string(),
            ));
        }
    };
    let when = match entry.get("when") {
        None => None,
        Some(when @ Value::Mapping(_)) => Some(
            serde_yaml::from_value::<JobTriggers>(when.clone()).map_err(|error| {
                (
                    "when",
                    format!("job `{job}`'s context `{name}` has a `when:` cigen can't read: {error}"),
                    "`when:` takes the keys of a job's `triggers:`: `pushes`, `tags`, `pull_requests`, `schedules` and `manual`.".to_string(),
                )
            })?,
        ),
        Some(_) => {
            return Err((
                "when",
                format!("job `{job}`'s context `{name}` has a `when:` that isn't a mapping"),
                "`when:` takes the keys of a job's `triggers:`, such as `{ pushes: ['**', '!main'] }`.".to_string(),
            ));
        }
    };
    let trust = match entry.get("trust") {
        None => None,
        Some(Value::String(reason)) if !reason.trim().is_empty() => Some(reason.clone()),
        Some(_) => {
            return Err((
                "trust",
                format!("job `{job}`'s context `{name}` has a `trust` that isn't a reason"),
                "Write why the context never changes the job's result: `trust: 'it only signs commits'`.".to_string(),
            ));
        }
    };
    if trust.is_some() && when.is_none() {
        return Err((
            "trust",
            format!(
                "job `{job}`'s context `{name}` has `trust` but no `when:`: a context in every pipeline is hashed alike in each"
            ),
            "Remove `trust`, or add the `when:` it's for.".to_string(),
        ));
    }
    Ok(Parsed { name, when, trust })
}

/// A job whose own environment sets [`VARIABLE`], which the plan writes.
fn sets_variable(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (name, job) in &config.jobs {
        let circleci_env = (job.circleci.as_ref())
            .and_then(|block| block.get("environment"))
            .and_then(Value::as_mapping)
            .is_some_and(|env| env.contains_key(VARIABLE));
        if job.env.contains_key(VARIABLE) || circleci_env {
            let workflow = job.workflow.as_deref().unwrap_or_default();
            let id = job.config_id.as_deref().unwrap_or(name);
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("job `{name}` sets `{VARIABLE}`, which cigen's plan writes on CircleCI: it names the contexts the job was given"),
                )
                .at(&["workflows", workflow, "jobs", id, "env"])
                .suggest(format!("Use another name for the variable; `{VARIABLE}` is cigen's.")),
            );
        }
    }
    errors
}

/// Whether `job`'s hash takes the plan's choice of its contexts: it has an untrusted context with
/// `when:` (#1131). A trusted one is left out of the hash, so a job whose contexts with `when:`
/// are all trusted hashes alike in every pipeline and reads no choice; the plan still removes
/// the ones it doesn't attach.
pub fn hashes_choice(job: &crate::schema::Job) -> bool {
    (job.pipeline_contexts.iter()).any(|context| context.trust.is_none())
}

/// Per job id, the jobs in its hash whose chosen contexts it takes ([`hashes_choice`]): itself
/// and every job it needs, directly or further on (the needs the hasher follows, through an
/// approval), by the ids `config.jobs` uses. Only jobs with such a job in their hash are listed,
/// and the map is empty when no job hashes a choice, without working out the needs.
pub fn hashed_jobs(config: &CigenConfig) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
    let chosen = |id: &String| (config.jobs.get(id)).is_some_and(hashes_choice);
    if !config.jobs.keys().any(chosen) {
        return Ok(BTreeMap::new());
    }
    let needs = crate::orchestrator::hashed_needs(config)?;
    let mut hashed = BTreeMap::new();
    for id in config.jobs.keys() {
        let mut seen = std::collections::BTreeSet::new();
        let mut stack = vec![id.clone()];
        while let Some(job) = stack.pop() {
            if seen.insert(job.clone()) {
                stack.extend(needs.get(&job).into_iter().flatten().cloned());
            }
        }
        let jobs: Vec<String> = seen.into_iter().filter(chosen).collect();
        if !jobs.is_empty() {
            hashed.insert(id.clone(), jobs);
        }
    }
    Ok(hashed)
}
