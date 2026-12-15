//! A job's `triggers:` (#827): the pipelines of its workflow it runs in, in the workflow's own
//! terms. They can only narrow the workflow's: a kind of pipeline, a schedule's name or a branch
//! or tag the workflow never runs in is an error, as is a job left in a pipeline that one it
//! `needs` is left out of (the edge would wait for a job that isn't there). `after` only orders
//! jobs, so it may name a limited job freely. CircleCI only: GitHub Actions refuses them.
//!
//! Patterns are compared conservatively: a job's patterns are within another's when the lists
//! are the same, or when each one that takes names in (not `!`) is a plain name the other's
//! patterns take. Anything else is refused with what to write, never guessed at.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, JobTriggers, PullRequests, Triggers};
use cigen_filterpattern::Patterns;
use std::collections::BTreeSet;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let limited: Vec<(&String, &JobTriggers)> = (config.jobs.iter())
        .filter_map(|(name, job)| job.triggers.as_ref().map(|triggers| (name, triggers)))
        .collect();
    if limited.is_empty() {
        return errors;
    }
    if config.providers.iter().any(|provider| provider == "github") {
        let (name, _) = limited[0];
        let job = &config.jobs[name];
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let id = job.config_id.as_deref().unwrap_or(name);
        errors.push(
            ConfigError::new(
                ErrorCode::InvalidTriggers,
                format!("job `{name}` has `triggers:`, which GitHub Actions doesn't support yet, only CircleCI does"),
            )
            .at(&["workflows", workflow, "jobs", id, "triggers"])
            .suggest("Remove the job's `triggers:` for GitHub Actions, or move the job into a workflow of its own whose `triggers:` say where it runs."),
        );
        return errors;
    }
    for (name, triggers) in &limited {
        let job = &config.jobs[*name];
        let workflow_name = job.workflow.as_deref().unwrap_or_default();
        let id = job.config_id.as_deref().unwrap_or(name);
        let error = |key: &str, message: String, fix: &str| {
            let mut path = vec!["workflows", workflow_name, "jobs", id, "triggers"];
            if !key.is_empty() {
                path.push(key);
            }
            ConfigError::new(ErrorCode::InvalidTriggers, message)
                .at(&path)
                .suggest(fix)
        };
        let Some(workflow) = config
            .workflows
            .get(workflow_name)
            .and_then(|workflow| workflow.triggers.as_ref())
        else {
            errors.push(error(
                "",
                format!("job `{name}` has `triggers:`, but its workflow `{workflow_name}` has none for them to narrow"),
                "Give the workflow `triggers:` naming every pipeline it runs in, then narrow the job's to some of them.",
            ));
            continue;
        };
        errors.extend(narrows(name, triggers, workflow, &error));
    }
    errors.extend(needs(config));
    errors
}

/// The errors in `triggers`, job `name`'s, as a narrowing of its workflow's.
fn narrows(
    name: &str,
    triggers: &JobTriggers,
    workflow: &Triggers,
    error: &dyn Fn(&str, String, &str) -> ConfigError,
) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    if triggers.pushes.is_none()
        && triggers.tags.is_none()
        && triggers.pull_requests.is_none()
        && triggers.schedules.is_empty()
        && !triggers.manual
    {
        errors.push(error(
            "",
            format!("job `{name}`'s `triggers:` names no pipeline, so it would never run"),
            "Name the pipelines it runs in (`pushes`, `tags`, `pull_requests`, `schedules` or `manual`), or remove the job.",
        ));
        return errors;
    }
    for (key, patterns, theirs) in [
        ("pushes", &triggers.pushes, &workflow.pushes),
        ("tags", &triggers.tags, &workflow.tags),
    ] {
        let Some(patterns) = patterns else {
            continue;
        };
        if let Some(problem) =
            super::triggers::check_patterns(patterns, |message, fix| error(key, message, fix))
        {
            errors.push(problem);
            continue;
        }
        let Some(theirs) = theirs else {
            errors.push(error(
                key,
                format!("job `{name}` has `{key}`, but its workflow's `triggers:` has none, so it never runs in those pipelines"),
                &format!("Add `{key}` to the workflow's `triggers:`, or remove it from the job's."),
            ));
            continue;
        };
        if let Some(plain) = plain_names(patterns)
            .into_iter()
            .find(|plain| !takes(theirs, plain))
        {
            errors.push(error(
                key,
                format!("job `{name}`'s `{key}` names `{plain}`, which its workflow's `{key}` never takes"),
                &format!("Name only what the workflow's `{key}` takes ({}).", theirs.join(", ")),
            ));
        }
    }
    if let Some(pull_requests) = &triggers.pull_requests {
        match (pull_requests, &workflow.pull_requests) {
            (PullRequests::Any(false), _) => errors.push(error(
                "pull_requests",
                "`pull_requests: false` turns nothing off".to_string(),
                "Remove `pull_requests` to leave the job out of pull requests' pipelines.",
            )),
            (_, None | Some(PullRequests::Any(false))) => errors.push(error(
                "pull_requests",
                format!("job `{name}` has `pull_requests`, but its workflow's `triggers:` doesn't run on pull requests"),
                "Add `pull_requests` to the workflow's `triggers:`, or remove it from the job's.",
            )),
            _ => {}
        }
    }
    let schedules: BTreeSet<&str> = workflow.schedules.iter().map(|s| s.name.as_str()).collect();
    if let Some(unknown) = triggers
        .schedules
        .iter()
        .find(|schedule| !schedules.contains(schedule.as_str()))
    {
        errors.push(error(
            "schedules",
            format!("job `{name}` names schedule `{unknown}`, which its workflow's `triggers:` doesn't list"),
            &match schedules.is_empty() {
                true => "Add the schedule to the workflow's `triggers: { schedules }`, with its cron.".to_string(),
                false => format!("Name one of the workflow's schedules: {}.", schedules.iter().copied().collect::<Vec<_>>().join(", ")),
            },
        ));
    }
    if triggers.manual && !workflow.manual {
        errors.push(error(
            "manual",
            format!("job `{name}` has `manual: true`, but its workflow can't be started by hand"),
            "Add `manual: true` to the workflow's `triggers:`, or remove it from the job's.",
        ));
    }
    errors
}

/// The patterns in `patterns` that take names in and are plain names, with `\` escapes undone.
/// `None` for each one with a wildcard.
fn plain_names(patterns: &[String]) -> Vec<String> {
    patterns
        .iter()
        .filter(|pattern| !pattern.starts_with('!'))
        .filter_map(|pattern| plain(pattern))
        .collect()
}

/// `pattern` as the one name it takes, or `None` when it has a wildcard.
fn plain(pattern: &str) -> Option<String> {
    let mut name = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => name.push(chars.next()?),
            '*' | '?' | '+' | '[' | ']' => return None,
            c => name.push(c),
        }
    }
    Some(name)
}

fn takes(patterns: &[String], name: &str) -> bool {
    Patterns::parse(patterns.iter().map(String::as_str)).is_ok_and(|p| p.is_match(name))
}

/// Whether every pipeline `inner`'s patterns take, `outer`'s take too, as far as can be told:
/// the same list, or plain names `outer` takes.
fn within(inner: &[String], outer: &[String]) -> bool {
    inner == outer
        || inner
            .iter()
            .filter(|p| !p.starts_with('!'))
            .all(|pattern| plain(pattern).is_some_and(|name| takes(outer, &name)))
}

/// The first kind of pipeline `outer` leaves a job out of that `inner` (`None`: no `triggers:`,
/// every pipeline) doesn't, described for an error. `None` when `inner` is within `outer`.
fn escapes(inner: Option<&JobTriggers>, outer: &JobTriggers) -> Option<String> {
    let Some(inner) = inner else {
        return Some(format!("every pipeline but {}", summary(outer)));
    };
    for (key, mine, theirs) in [
        ("pushes", &inner.pushes, &outer.pushes),
        ("tags", &inner.tags, &outer.tags),
    ] {
        if let Some(mine) = mine {
            match theirs {
                None => return Some(format!("every pipeline its `{key}` would take")),
                Some(theirs) if !within(mine, theirs) => {
                    return Some(format!(
                        "some pipelines `{key}: [{}]` takes",
                        mine.join(", ")
                    ));
                }
                _ => {}
            }
        }
    }
    match (&inner.pull_requests, &outer.pull_requests) {
        (Some(_), None) => return Some("pull requests' pipelines".to_string()),
        (Some(mine), Some(theirs)) if mine != theirs && *theirs != PullRequests::Any(true) => {
            return Some("some pull requests' pipelines".to_string());
        }
        _ => {}
    }
    if let Some(schedule) = inner
        .schedules
        .iter()
        .find(|schedule| !outer.schedules.contains(schedule))
    {
        return Some(format!("scheduled pipeline `{schedule}`"));
    }
    if inner.manual && !outer.manual {
        return Some("pipelines started by hand".to_string());
    }
    None
}

/// The pipelines `triggers` name, for an error: `pushes ['**', '!main'] and schedule nightly`.
fn summary(triggers: &JobTriggers) -> String {
    let quoted = |patterns: &[String]| {
        patterns
            .iter()
            .map(|p| format!("'{p}'"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut parts = Vec::new();
    if let Some(pushes) = &triggers.pushes {
        parts.push(format!("pushes [{}]", quoted(pushes)));
    }
    if let Some(tags) = &triggers.tags {
        parts.push(format!("tags [{}]", quoted(tags)));
    }
    if triggers.pull_requests.is_some() {
        parts.push("pull requests".to_string());
    }
    for schedule in &triggers.schedules {
        parts.push(format!("schedule `{schedule}`"));
    }
    if triggers.manual {
        parts.push("runs started by hand".to_string());
    }
    parts.join(" and ")
}

/// A job left in a pipeline that a job it `needs` is left out of, or the job that builds its
/// image (`image: { built_by }`): that one is only in its `after`, but the job pulls the tag the
/// build pushes, so with the build left out nothing pushes it.
fn needs(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (name, job) in &config.jobs {
        let id = job.config_id.as_deref().unwrap_or(name);
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let upstreams = (job.needs.iter().map(|need| (need, "needs")))
            .chain(job.image_built_by.iter().map(|build| (build, "image")));
        for (need, key) in upstreams {
            let Some(upstream) = config.jobs.get(need) else {
                continue;
            };
            let Some(outer) = &upstream.triggers else {
                continue;
            };
            let Some(pipeline) = escapes(job.triggers.as_ref(), outer) else {
                continue;
            };
            let (relation, waits) = match key {
                "needs" => (
                    format!("needs `{need}`"),
                    "it would wait for a job that never runs",
                ),
                _ => (
                    format!("runs in the image `{need}` builds"),
                    "nothing would push the tag it pulls",
                ),
            };
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidTriggers,
                    format!("job `{name}` {relation}, which is left out of {pipeline}, but `{name}` isn't, so {waits}"),
                )
                .at(&["workflows", workflow, "jobs", id, key])
                .suggest(match key {
                    "needs" => format!("Give `{name}` `triggers:` within `{need}`'s (the same patterns, or plain names they take), or put `{need}` in its `after` if it uses nothing `{need}` makes."),
                    _ => format!("Give `{name}` `triggers:` within `{need}`'s (the same patterns, or plain names they take), or take them off `{need}`."),
                }),
            );
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::{plain, within};

    fn list(patterns: &[&str]) -> Vec<String> {
        patterns.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn a_plain_pattern_is_its_one_name() {
        assert_eq!(plain("main").as_deref(), Some("main"));
        assert_eq!(plain("a\\*b").as_deref(), Some("a*b"));
        assert_eq!(plain("release/*"), None);
        assert_eq!(plain("v?"), None);
    }

    #[test]
    fn patterns_are_within_others_only_when_it_can_be_told() {
        let feature = list(&["**", "!main"]);
        assert!(within(&feature, &feature));
        assert!(within(&list(&["fix/x"]), &feature));
        assert!(!within(&list(&["main"]), &feature));
        assert!(!within(&list(&["release/*"]), &list(&["**"])));
        assert!(within(&list(&["fix/x", "!fix/y"]), &feature));
    }
}
