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
//! - `schedules`: a scheduled pipeline, by `circleci: { scheduled_pipeline_signal }`. With
//!   `pipeline.schedule.name`, a schedule whose name the triggers list; with
//!   `pipeline.trigger.type`, any schedule (the core refuses workflows that name different ones);
//!   with `none`, the core refuses `schedules`.
//!
//! - `tags`: `<< pipeline.git.tag >>` isn't empty and matches the patterns, read as `pushes`
//!   are. Every job of such a workflow gets a tag filter (`tag_pipelines.rs`), without which
//!   CircleCI runs none for a tag; `pushes` and `pull_requests` then also say the tag is empty.
//!
//! The rest apply only to pipelines that aren't scheduled, as GitHub's `push` never fires for a
//! schedule, so a workflow with `triggers:` and no `schedules` never runs on a schedule.

use crate::options::ScheduledSignal;
use anyhow::{Context, Result, bail};
use cigen::plugin::protocol::CigenSchema;
use cigen::schema::Triggers;
use cigen_filterpattern::Patterns;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// Each workflow's triggers, by workflow id.
pub(crate) fn extract(
    schema: &CigenSchema,
    signal: ScheduledSignal,
) -> Result<BTreeMap<String, Triggers>> {
    let mut triggers = BTreeMap::new();
    for workflow in &schema.workflows {
        if workflow.triggers_yaml.trim().is_empty() {
            continue;
        }
        let parsed: Triggers = serde_yaml::from_str(&workflow.triggers_yaml)
            .with_context(|| format!("workflow `{}`'s triggers", workflow.id))?;
        if !parsed.schedules.is_empty() && signal == ScheduledSignal::None {
            bail!(
                "workflow `{}` has `schedules`, but `scheduled_pipeline_signal: none` can't tell a scheduled pipeline apart",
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

fn equal(left: Value, right: &str) -> Value {
    single("equal", Value::Sequence(vec![left, right.into()]))
}

const TRIGGER_TYPE: &str = "<< pipeline.trigger.type >>";
const SCHEDULE_NAME: &str = "<< pipeline.schedule.name >>";

/// True in a scheduled pipeline, when the signal can tell.
fn scheduled(signal: ScheduledSignal) -> Option<Value> {
    match signal {
        ScheduledSignal::TriggerType => Some(equal("schedule".into(), TRIGGER_TYPE)),
        ScheduledSignal::ScheduleName => Some(single("not", equal("".into(), SCHEDULE_NAME))),
        ScheduledSignal::None => None,
    }
}

/// True in a pipeline one of `triggers`' schedules started.
fn schedule_match(triggers: &Triggers, signal: ScheduledSignal) -> Result<Option<Value>> {
    if triggers.schedules.is_empty() {
        return Ok(None);
    }
    Ok(Some(match signal {
        ScheduledSignal::ScheduleName => {
            let mut names: Vec<Value> = triggers
                .schedules
                .iter()
                .map(|schedule| equal(schedule.name.clone().into(), SCHEDULE_NAME))
                .collect();
            if names.len() == 1 {
                names.remove(0)
            } else {
                single("or", Value::Sequence(names))
            }
        }
        ScheduledSignal::TriggerType => equal("schedule".into(), TRIGGER_TYPE),
        ScheduledSignal::None => {
            bail!("`scheduled_pipeline_signal: none` can't tell a schedule apart")
        }
    }))
}

/// The statement that selects the pipelines `triggers` start.
pub(crate) fn when(workflow: &str, triggers: &Triggers, signal: ScheduledSignal) -> Result<Value> {
    const BRANCH: &str = "<< pipeline.git.branch >>";
    const TAG: &str = "<< pipeline.git.tag >>";
    let mut any = Vec::new();
    let branch = if triggers.pull_requests.is_some() {
        // Any branch: every pipeline that builds one.
        Some(matches(".+", BRANCH))
    } else if let Some(pushes) = &triggers.pushes {
        Some(pattern_list(pushes, BRANCH)?)
    } else {
        None
    };
    // Only values compared: in a GitHub OAuth project an empty value counts as true.
    let no_tag = equal("".into(), TAG);
    match (branch, &triggers.tags) {
        // A tag's branch is empty, but a pattern may match an empty name.
        (Some(branch), Some(_)) => {
            any.push(single("and", Value::Sequence(vec![no_tag.clone(), branch])))
        }
        (Some(branch), None) => any.push(branch),
        (None, _) => {}
    }
    if let Some(tags) = &triggers.tags {
        any.push(single(
            "and",
            Value::Sequence(vec![single("not", no_tag), pattern_list(tags, TAG)?]),
        ));
    }
    if triggers.manual {
        any.push(equal(
            true.into(),
            &format!("<< pipeline.parameters.{} >>", manual_parameter(workflow)),
        ));
    }
    let unscheduled = match any.len() {
        0 => None,
        1 => Some(any.remove(0)),
        _ => Some(single("or", Value::Sequence(any))),
    };
    // Pushes, pull requests and manual runs never start a scheduled pipeline.
    let unscheduled = match (unscheduled, scheduled(signal)) {
        (Some(statement), Some(scheduled)) => Some(single(
            "and",
            Value::Sequence(vec![single("not", scheduled), statement]),
        )),
        (statement, _) => statement,
    };
    Ok(match (unscheduled, schedule_match(triggers, signal)?) {
        (Some(statement), Some(schedule)) => {
            single("or", Value::Sequence(vec![statement, schedule]))
        }
        (Some(statement), None) | (None, Some(statement)) => statement,
        (None, None) => bail!("workflow `{workflow}`'s triggers select nothing CircleCI renders"),
    })
}
