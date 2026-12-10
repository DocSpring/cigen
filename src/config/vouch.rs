//! A step's `vouch:` (#431): a reason, in text, for a `run:` step cigen can't read all of. Only a
//! `run:` step may hold one: a step that calls a command, a `uses:` step, a cache step and a
//! `- modules:` step (`schema::step_parse`) are refused, naming the step, as is a `vouch` inside
//! `run:`'s own mapping, where it would reach the provider, or anywhere else inside a step (a
//! `uses:` step's `with:`, an `env:`, a command call's parameters), and a misspelt one
//! (`vouches:`), which would reach the provider instead of counting.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, RunCommand, Step};
use serde_yaml::Value;

/// Every misplaced or empty `vouch` in the jobs' and the commands' steps.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (list, steps) in super::when_skipped::step_lists(job) {
            for (index, step) in steps.iter().enumerate() {
                let index = index.to_string();
                let mut at = vec!["workflows", workflow, "jobs", id];
                at.extend(list);
                at.push(&index);
                let owner = format!("job `{id}`");
                errors.extend(step_error(config, step, &owner, &index, &at));
            }
        }
    }
    for (name, command) in &config.commands {
        for (index, step) in command.steps.iter().enumerate() {
            let index = index.to_string();
            let at = ["commands", name, "steps", &index];
            let owner = format!("command `{name}`");
            errors.extend(step_error(config, step, &owner, &index, &at));
        }
    }
    errors
}

/// A `vouch` key nested inside `step`, or a misspelt one beside its `run:`, if any: only the
/// `vouch` beside a `run:` step's `run:` counts.
fn nested_error(step: &Step, label: &str, at: &[&str]) -> Option<ConfigError> {
    let mut value = serde_yaml::to_value(step).ok()?;
    if let (Step::Run(_), Value::Mapping(map)) = (step, &mut value) {
        map.remove("vouch");
        let misspelt = map
            .keys()
            .filter_map(Value::as_str)
            .find(|key| key.starts_with("vouch") || strsim::damerau_levenshtein(key, "vouch") == 1);
        if let Some(key) = misspelt {
            return Some(
                ConfigError::new(ErrorCode::InvalidValue, format!("{label} has `{key}`, which isn't a key cigen knows"))
                    .at(at)
                    .suggest("did you mean `vouch`? Without it the step's refusal stays, and the key reaches the provider."),
            );
        }
    }
    let Value::Mapping(map) = &value else {
        return None;
    };
    let inside = map
        .iter()
        .find_map(|(key, item)| Some((key.as_str()?, holds_vouch(item)?)))?;
    Some(
        ConfigError::new(
            ErrorCode::InvalidValue,
            format!("{label} has `vouch` inside `{}`, where it doesn't count and would reach the provider", inside.0),
        )
        .at(at)
        .suggest("Remove it: only `vouch` beside a `run:` step's `run:` counts, as in `- run: make` then `vouch: \"<why>\"`."),
    )
}

/// Whether `value` holds a mapping with a `vouch` key, at any depth.
fn holds_vouch(value: &Value) -> Option<()> {
    match value {
        Value::Mapping(map) if map.contains_key("vouch") => Some(()),
        Value::Mapping(map) => map.values().find_map(holds_vouch),
        Value::Sequence(items) => items.iter().find_map(holds_vouch),
        Value::Tagged(tagged) => holds_vouch(&tagged.value),
        _ => None,
    }
}

/// What's wrong with `step`'s `vouch`, if anything. `owner` names the job or command it's in.
fn step_error(
    config: &CigenConfig,
    step: &Step,
    owner: &str,
    index: &str,
    at: &[&str],
) -> Option<ConfigError> {
    let label = format!("step {index} of {owner}");
    let misplaced = |kind: &str| {
        ConfigError::new(
            ErrorCode::InvalidValue,
            format!("{label} is {kind}, which can't hold `vouch`"),
        )
        .at(at)
        .suggest(
            "Remove `vouch`: only a `run:` step may hold one, since cigen reads only a `run:` \
             step's script. Put the vouch on a `run:` step inside the command instead, or leave it \
             out.",
        )
    };
    let top = top_error(config, step, &label, at, misplaced);
    top.or_else(|| nested_error(step, &label, at))
}

/// What's wrong with the `vouch` beside `step`'s other keys, if anything.
fn top_error(
    config: &CigenConfig,
    step: &Step,
    label: &str,
    at: &[&str],
    misplaced: impl Fn(&str) -> ConfigError,
) -> Option<ConfigError> {
    match step {
        Step::Run(run) => {
            if let RunCommand::Options(options) = &run.run
                && options.extra.contains_key("vouch")
            {
                return Some(
                    ConfigError::new(
                        ErrorCode::InvalidValue,
                        format!("{label} has `vouch` inside `run:`, where it would reach the provider"),
                    )
                    .at(at)
                    .suggest("Move `vouch` out of `run:`, beside it: `- run: {...}` then `vouch: \"<why>\"`."),
                );
            }
            match &run.vouch {
                None => None,
                Some(Value::String(reason)) if !reason.trim().is_empty() => None,
                Some(_) => Some(
                    ConfigError::new(
                        ErrorCode::InvalidValue,
                        format!("{label} has a `vouch` that isn't a reason in text"),
                    )
                    .at(at)
                    .suggest(
                        "Say why the step needs nothing cigen can't hash, as in `vouch: \"links \
                         gems from the image; runs no project file\"`, or remove `vouch`.",
                    ),
                ),
            }
        }
        Step::Uses(uses) if uses.extra.contains_key("vouch") => {
            Some(misplaced(&format!("a `uses: {}` step", uses.uses)))
        }
        Step::RestoreCache { restore_cache } if restore_cache.extra.contains_key("vouch") => {
            Some(misplaced("a `restore_cache` step"))
        }
        Step::SaveCache { save_cache } if save_cache.extra.contains_key("vouch") => {
            Some(misplaced("a `save_cache` step"))
        }
        Step::Custom(Value::Mapping(map)) if map.contains_key("vouch") => {
            // `- vouch: {…}` alone calls a command named `vouch`, if there is one.
            if map.len() == 1 && config.commands.contains_key("vouch") {
                return None;
            }
            let called = map
                .keys()
                .filter_map(Value::as_str)
                .find(|key| *key != "vouch")
                .map_or("a step that runs nothing".to_string(), |name| {
                    format!("a step that calls `{name}`")
                });
            Some(misplaced(&called))
        }
        _ => None,
    }
}
