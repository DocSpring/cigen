//! A workflow's `triggers:` (`schema::Triggers`): checked here, then lowered into the workflow's
//! GitHub `on:`, which everything that reads a workflow's triggers already reads (the provider,
//! `cigen plan`'s scheduled-only check, replay). The CircleCI provider gets them as they're
//! written and renders all but `tags` as its workflow's `when:`; `tags` on CircleCI, and
//! `schedules` its `scheduled_pipeline_signal` can't tell apart, are errors rather than triggers
//! it would ignore.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, PullRequests, SkipMode, Triggers};
use cigen_filterpattern::Patterns;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;

/// The warning's stable code, in `--format json` output.
pub const WARNING_CODE: &str = "gate_without_pull_requests";

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (name, workflow) in &config.workflows {
        let Some(triggers) = &workflow.triggers else {
            continue;
        };
        let at = |key: &str| -> Vec<String> {
            let mut path = vec![
                "workflows".to_string(),
                name.clone(),
                "triggers".to_string(),
            ];
            if !key.is_empty() {
                path.push(key.to_string());
            }
            path
        };
        let error = |key: &str, message: String, fix: &str| {
            let path = at(key);
            let path: Vec<&str> = path.iter().map(String::as_str).collect();
            ConfigError::new(ErrorCode::InvalidTriggers, message)
                .at(&path)
                .suggest(fix)
        };
        if config
            .providers
            .iter()
            .any(|provider| provider == "circleci")
        {
            if triggers.tags.is_some() {
                errors.push(error(
                    "tags",
                    format!("workflow `{name}` has `triggers: {{ tags }}`, which CircleCI doesn't render yet"),
                    "Generate GitHub Actions only, or leave it out: on CircleCI, `pushes`, `pull_requests`, `schedules` and `manual` work.",
                ));
            }
            if !triggers.schedules.is_empty()
                && let Some((message, fix)) = circleci_schedules(config, name, triggers)
            {
                errors.push(error("schedules", message, fix));
            }
        }
        if workflow
            .github
            .as_ref()
            .is_some_and(|block| block.contains_key("on"))
        {
            errors.push(error(
                "",
                format!("workflow `{name}` has both `triggers:` and an `on:` in its `github:` block"),
                "Keep one: `triggers:` for what every provider renders, or `github: { on: }` for GitHub Actions' own events.",
            ));
        }
        if is_empty(triggers) {
            errors.push(error(
                "",
                format!("workflow `{name}`'s `triggers:` names nothing that starts it"),
                "Set `pushes`, `tags`, `pull_requests`, `schedules` or `manual`, or remove `triggers:` for the default.",
            ));
        }
        for (key, patterns) in [("pushes", &triggers.pushes), ("tags", &triggers.tags)] {
            if let Some(patterns) = patterns {
                errors.extend(check_patterns(patterns, |message, fix| {
                    error(key, message, fix)
                }));
            }
        }
        match &triggers.pull_requests {
            Some(PullRequests::Any(false)) => errors.push(error(
                "pull_requests",
                "`pull_requests: false` turns nothing off".to_string(),
                "Remove `pull_requests` to leave pull requests out, or set it to `true` or to base-branch patterns.",
            )),
            Some(PullRequests::Bases(patterns)) => {
                errors.extend(check_patterns(patterns, |message, fix| {
                    error("pull_requests", message, fix)
                }));
            }
            _ => {}
        }
        let mut names = BTreeSet::new();
        for schedule in &triggers.schedules {
            if schedule.name.trim().is_empty() {
                errors.push(error(
                    "schedules",
                    "a schedule has an empty `name`".to_string(),
                    "Name it: each schedule needs its own name.",
                ));
            } else if !names.insert(schedule.name.as_str()) {
                errors.push(error(
                    "schedules",
                    format!("two schedules are named `{}`", schedule.name),
                    "Give each schedule its own name.",
                ));
            }
            if let Err(problem) = check_cron(&schedule.cron) {
                errors.push(error(
                    "schedules",
                    format!("schedule `{}`'s cron `{}` {problem}", schedule.name, schedule.cron),
                    "Write five fields (minute, hour, day of month, month, day of week) in UTC: `0 3 * * *` is 03:00 every day.",
                ));
            }
        }
    }
    errors
}

/// The values `circleci: { scheduled_pipeline_signal }` takes, the first the default.
const SIGNALS: [&str; 3] = ["pipeline.trigger.type", "pipeline.schedule.name", "none"];

/// `circleci: { scheduled_pipeline_signal }`, or the default when it's not set; `Err` holds what
/// was written when it's none of `SIGNALS`.
fn scheduled_signal(config: &CigenConfig) -> Result<&'static str, String> {
    let Some(value) = config
        .circleci
        .as_ref()
        .and_then(|block| block.get("scheduled_pipeline_signal"))
    else {
        return Ok(SIGNALS[0]);
    };
    value
        .as_str()
        .and_then(|written| SIGNALS.into_iter().find(|signal| *signal == written))
        .ok_or_else(|| {
            serde_yaml::to_string(value)
                .unwrap_or_default()
                .trim()
                .to_string()
        })
}

/// What CircleCI pastes in raw where a `when` compares `<< pipeline.schedule.name >>`, so a
/// schedule name can't hold it: `<<` and `>>` (another value, substituted) and quotes.
fn unsafe_schedule_name(name: &str) -> bool {
    name.contains("<<") || name.contains(">>") || name.contains(['\'', '"'])
}

/// Why CircleCI can't tell `workflow`'s schedules apart, if it can't: `none` reads no value, and
/// `pipeline.trigger.type` says only that a pipeline is scheduled, not which schedule started it.
fn circleci_schedules(
    config: &CigenConfig,
    workflow: &str,
    triggers: &Triggers,
) -> Option<(String, &'static str)> {
    match scheduled_signal(config) {
        Err(written) => Some((
            format!(
                "workflow `{workflow}` has `triggers: {{ schedules }}`, but `scheduled_pipeline_signal: {written}` isn't a value cigen knows"
            ),
            "Set `circleci: { scheduled_pipeline_signal }` to `pipeline.trigger.type` (the default), `pipeline.schedule.name` or `none`.",
        )),
        Ok("none") => Some((
            format!(
                "workflow `{workflow}` has `triggers: {{ schedules }}`, but `scheduled_pipeline_signal: none` can't tell a scheduled pipeline apart"
            ),
            "Leave `schedules` out, or set `circleci: { scheduled_pipeline_signal }` to a value your CircleCI pipelines define.",
        )),
        Ok("pipeline.schedule.name") => triggers
            .schedules
            .iter()
            .find(|schedule| unsafe_schedule_name(&schedule.name))
            .map(|schedule| (
                format!(
                    "workflow `{workflow}`'s schedule `{}` has `<<`, `>>` or a quote, which CircleCI would paste into the workflow's `when` as written, so the schedule would never run it",
                    schedule.name
                ),
                "Rename the schedule, here and in the CircleCI project's settings, without `<<`, `>>` or quotes.",
            )),
        Ok(_) => {
            let names = |triggers: &Triggers| -> BTreeSet<String> {
                triggers
                    .schedules
                    .iter()
                    .map(|schedule| schedule.name.clone())
                    .collect()
            };
            let mine = names(triggers);
            let other = config.workflows.iter().find(|(other, settings)| {
                other.as_str() != workflow
                    && settings
                        .triggers
                        .as_ref()
                        .is_some_and(|t| !t.schedules.is_empty() && names(t) != mine)
            });
            other.map(|(other, _)| (
                format!("workflows `{workflow}` and `{other}` name different schedules, which `pipeline.trigger.type` can't tell apart: every scheduled pipeline would run both"),
                "Give every workflow with schedules the same schedule names, or set `circleci: { scheduled_pipeline_signal: pipeline.schedule.name }` where your CircleCI pipelines define it.",
            ))
        }
    }
}

fn is_empty(triggers: &Triggers) -> bool {
    triggers.pushes.is_none()
        && triggers.tags.is_none()
        && triggers.pull_requests.is_none()
        && triggers.schedules.is_empty()
        && !triggers.manual
}

fn check_patterns(
    patterns: &[String],
    error: impl Fn(String, &str) -> ConfigError,
) -> Option<ConfigError> {
    if patterns.is_empty() {
        return Some(error(
            "an empty list selects nothing".to_string(),
            "List at least one pattern (`'**'` for every name), or remove the key.",
        ));
    }
    Patterns::parse(patterns.iter().map(String::as_str))
        .err()
        .map(|problem| {
            error(
                problem.to_string(),
                "Write GitHub's filter patterns: `*` within one `/`-separated part, `**` across them, `?` and `+` after a character or `[...]`, a leading `!` to exclude, and `\\` before a character to match it literally.",
            )
        })
}

/// Five fields of digits, names and `* , - /`. The provider checks the rest of the syntax.
fn check_cron(cron: &str) -> Result<(), String> {
    let fields: Vec<&str> = cron.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!("has {} fields, not 5", fields.len()));
    }
    if let Some(field) = fields.iter().find(|field| {
        !field
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "*,-/".contains(c))
    }) {
        return Err(format!("has `{field}`, which isn't a cron field"));
    }
    Ok(())
}

/// Writes each workflow's `triggers:` into its `github:` block as `on:`. Run after `check`.
pub fn lower(config: &mut CigenConfig) {
    for workflow in config.workflows.values_mut() {
        let Some(triggers) = &workflow.triggers else {
            continue;
        };
        let on = github_on(triggers);
        workflow
            .github
            .get_or_insert_with(Mapping::new)
            .insert("on".into(), Value::Mapping(on));
    }
}

fn strings(patterns: &[String]) -> Value {
    Value::Sequence(patterns.iter().map(|p| Value::String(p.clone())).collect())
}

fn github_on(triggers: &Triggers) -> Mapping {
    let mut on = Mapping::new();
    if triggers.pushes.is_some() || triggers.tags.is_some() {
        let mut push = Mapping::new();
        if let Some(branches) = &triggers.pushes {
            push.insert("branches".into(), strings(branches));
        }
        if let Some(tags) = &triggers.tags {
            push.insert("tags".into(), strings(tags));
        }
        on.insert("push".into(), Value::Mapping(push));
    }
    if let Some(pull_requests) = &triggers.pull_requests {
        let mut filters = Mapping::new();
        if let PullRequests::Bases(branches) = pull_requests {
            filters.insert("branches".into(), strings(branches));
        }
        on.insert("pull_request".into(), Value::Mapping(filters.clone()));
        // A merge queue waits for the required checks of its merge group, as the default does.
        // Its `branches` match the branch it merges into, as a pull request's do.
        on.insert("merge_group".into(), Value::Mapping(filters));
    }
    if !triggers.schedules.is_empty() {
        let crons = triggers
            .schedules
            .iter()
            .map(|schedule| {
                let mut entry = Mapping::new();
                entry.insert("cron".into(), schedule.cron.clone().into());
                Value::Mapping(entry)
            })
            .collect();
        on.insert("schedule".into(), Value::Sequence(crons));
    }
    if triggers.manual {
        on.insert("workflow_dispatch".into(), Value::Mapping(Mapping::new()));
    }
    on
}

/// One warning for each workflow with a gate check whose `triggers:` leave out pull requests: the
/// gate never reports on a pull request, so as a required check it blocks every merge. On GitHub
/// Actions only a `skip: planner` workflow has a gate; on CircleCI every workflow does, and
/// `pushes` that take every branch run it on a pull request's branch too. Each provider names the
/// gate `cigen_gate`, or `cigen_gate_<workflow>` when it has several: GitHub counts the planned
/// workflows, CircleCI every workflow.
pub fn gate_warnings(config: &CigenConfig) -> Vec<String> {
    let has = |provider: &str| config.providers.iter().any(|p| p == provider);
    let planned = config
        .workflows
        .values()
        .filter(|workflow| workflow.skip_mode() == SkipMode::Planner)
        .count();
    let gate = |name: &str, several: bool| {
        if several {
            format!("`cigen_gate_{name}`")
        } else {
            "`cigen_gate`".to_string()
        }
    };
    let mut warnings = Vec::new();
    for (name, workflow) in &config.workflows {
        let Some(triggers) = &workflow.triggers else {
            continue;
        };
        // A workflow no push starts (only schedules or manual runs) has no gate on a branch's
        // commits for anyone to require.
        if triggers.pull_requests.is_some()
            || (triggers.pushes.is_none() && triggers.tags.is_none())
        {
            continue;
        }
        let mut gates = Vec::new();
        if has("github") && workflow.skip_mode() == SkipMode::Planner {
            gates.push(format!("{} on GitHub Actions", gate(name, planned > 1)));
        }
        if has("circleci") && !every_branch(triggers.pushes.as_deref()) {
            gates.push(format!(
                "{} on CircleCI",
                gate(name, config.workflows.len() > 1)
            ));
        }
        if gates.is_empty() {
            continue;
        }
        warnings.push(format!(
            "workflow `{name}`'s gate check ({}) never reports on a pull request, because its `triggers:` leave pull requests out: don't make it a required check, or no pull request can merge",
            gates.join(", and ")
        ));
    }
    warnings
}

/// Whether `pushes` take every branch, as `'**'` does: then a CircleCI pipeline on a pull
/// request's branch runs the workflow anyway.
fn every_branch(pushes: Option<&[String]>) -> bool {
    let Some(patterns) = pushes else {
        return false;
    };
    let Ok(patterns) = Patterns::parse(patterns.iter().map(String::as_str)) else {
        return false;
    };
    !patterns.iter().any(|pattern| pattern.is_negated())
        && patterns.iter().any(|pattern| pattern.as_str() == "**")
}

/// The warning's stable code for base branches CircleCI can't filter on.
pub const BASES_WARNING_CODE: &str = "circleci_ignores_pull_request_bases";

/// One warning for each workflow whose `pull_requests` names base branches when the config
/// generates CircleCI: a CircleCI pipeline builds a branch and knows no base, so there
/// `pull_requests` runs the workflow on every branch.
pub fn circleci_warnings(config: &CigenConfig) -> Vec<String> {
    if !config
        .providers
        .iter()
        .any(|provider| provider == "circleci")
    {
        return Vec::new();
    }
    config
        .workflows
        .iter()
        .filter(|(_, workflow)| {
            matches!(
                workflow.triggers.as_ref().and_then(|t| t.pull_requests.as_ref()),
                Some(PullRequests::Bases(_))
            )
        })
        .map(|(name, _)| {
            format!(
                "workflow `{name}`'s `pull_requests` names base branches, which CircleCI can't filter on: there it runs on every branch's pipeline"
            )
        })
        .collect()
}
