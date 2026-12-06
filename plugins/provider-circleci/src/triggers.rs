//! A workflow's `triggers:` on CircleCI, as the `when:` of its workflow in the continued config.
//! Every pipeline runs the setup workflow; the continued workflow runs only when the triggers
//! select the pipeline:
//!
//! - `pushes`: `<< pipeline.git.branch >>` matches the patterns, read in order as GitHub reads
//!   them (the last pattern that matches decides), as `and`, `or`, `not` and `matches`.
//! - `pull_requests`: CircleCI has no pull-request event, so any branch (the project's "only build
//!   pull requests" setting decides which branches get pipelines). A fork's pull request builds
//!   `pull/<n>`, which `pull_requests` selects and `pushes: [main]` doesn't.
//! - `manual`: the boolean pipeline parameter `run_<workflow>`, which a pipeline started by hand
//!   (or through the API) sets.
//!
//! `tags` and `schedules` aren't rendered yet: the core refuses them on CircleCI.

use anyhow::{Context, Result, bail};
use cigen::plugin::protocol::CigenSchema;
use cigen::schema::Triggers;
use cigen_filterpattern::Patterns;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// Each workflow's triggers, by workflow id.
pub(crate) fn extract(schema: &CigenSchema) -> Result<BTreeMap<String, Triggers>> {
    let mut triggers = BTreeMap::new();
    for workflow in &schema.workflows {
        if workflow.triggers_yaml.trim().is_empty() {
            continue;
        }
        let parsed: Triggers = serde_yaml::from_str(&workflow.triggers_yaml)
            .with_context(|| format!("workflow `{}`'s triggers", workflow.id))?;
        if parsed.tags.is_some() || !parsed.schedules.is_empty() {
            bail!(
                "workflow `{}`: CircleCI doesn't render `tags` or `schedules` triggers yet",
                workflow.id
            );
        }
        triggers.insert(workflow.id.clone(), parsed);
    }
    Ok(triggers)
}

/// The pipeline parameter a manual run of `workflow` sets.
pub(crate) fn manual_parameter(workflow: &str) -> String {
    format!("run_{workflow}")
}

/// Declares `run_<workflow>` for each workflow with `manual: true` among the config's pipeline
/// parameters, so the setup config, the continued config and the continuation all carry it.
pub(crate) fn add_manual_parameters(
    raw_config: &mut Value,
    triggers: &BTreeMap<String, Triggers>,
) -> Result<()> {
    let manual: Vec<&String> = triggers
        .iter()
        .filter(|(_, triggers)| triggers.manual)
        .map(|(workflow, _)| workflow)
        .collect();
    if manual.is_empty() {
        return Ok(());
    }
    let Value::Mapping(root) = raw_config else {
        bail!("the CircleCI config isn't a mapping");
    };
    let parameters = root
        .entry("parameters".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(parameters) = parameters else {
        bail!("the CircleCI `parameters:` isn't a mapping");
    };
    for workflow in manual {
        let name = manual_parameter(workflow);
        if parameters.contains_key(name.as_str()) {
            bail!(
                "workflow `{workflow}` has `triggers: {{ manual: true }}`, which declares the pipeline parameter `{name}`, and `parameters:` declares it too: rename yours"
            );
        }
        let mut definition = Mapping::new();
        definition.insert("type".into(), "boolean".into());
        definition.insert("default".into(), false.into());
        definition.insert(
            "description".into(),
            format!("Run the `{workflow}` workflow, whatever branch the pipeline is on").into(),
        );
        parameters.insert(name.into(), Value::Mapping(definition));
    }
    Ok(())
}

fn single(key: &str, value: Value) -> Value {
    let mut map = Mapping::new();
    map.insert(key.into(), value);
    Value::Mapping(map)
}

fn matches(regex: &str, value: &str) -> Value {
    let mut body = Mapping::new();
    body.insert("pattern".into(), regex.into());
    body.insert("value".into(), value.into());
    single("matches", Value::Mapping(body))
}

/// `value` against `patterns` in order: a positive pattern adds what it matches, a negative one
/// takes it away, so the last that matches decides. A leading negative pattern excludes nothing.
fn pattern_list(patterns: &[String], value: &str) -> Result<Value> {
    let parsed = Patterns::parse(patterns.iter().map(String::as_str))
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let mut statement: Option<Value> = None;
    for pattern in parsed.iter() {
        let matched = matches(pattern.regex(), value);
        statement = match (statement, pattern.is_negated()) {
            (None, true) => None,
            (None, false) => Some(matched),
            (Some(so_far), false) => Some(single("or", Value::Sequence(vec![so_far, matched]))),
            (Some(so_far), true) => Some(single(
                "and",
                Value::Sequence(vec![so_far, single("not", matched)]),
            )),
        };
    }
    statement.context("a pattern list needs a pattern without `!`")
}

/// The statement that selects the pipelines `triggers` start.
pub(crate) fn when(workflow: &str, triggers: &Triggers) -> Result<Value> {
    const BRANCH: &str = "<< pipeline.git.branch >>";
    let mut any = Vec::new();
    if triggers.pull_requests.is_some() {
        // Any branch: every pipeline that builds one.
        any.push(matches(".+", BRANCH));
    } else if let Some(pushes) = &triggers.pushes {
        any.push(pattern_list(pushes, BRANCH)?);
    }
    if triggers.manual {
        any.push(single(
            "equal",
            Value::Sequence(vec![
                true.into(),
                format!("<< pipeline.parameters.{} >>", manual_parameter(workflow)).into(),
            ]),
        ));
    }
    Ok(match any.len() {
        0 => bail!("workflow `{workflow}`'s triggers select nothing CircleCI renders"),
        1 => any.remove(0),
        _ => single("or", Value::Sequence(any)),
    })
}
