//! A step's `vouch:` (#431): a reason, in text, for a `run:` step cigen can't read all of. Only a
//! `run:` step may hold one: a step that calls a command, a `uses:` step, a cache step and a
//! `- modules:` step (`schema::step_parse`) are refused, naming the step, as is a `vouch` inside
//! `run:`'s own mapping, where it would reach the provider.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, RunCommand, Step};
use serde_yaml::Value;

/// Every misplaced or empty `vouch` in the jobs' and the commands' steps.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (index, step) in job.steps.iter().enumerate() {
            let index = index.to_string();
            let at = ["workflows", workflow, "jobs", id, "steps", &index];
            let owner = format!("job `{id}`");
            errors.extend(step_error(config, step, &owner, &index, &at));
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
