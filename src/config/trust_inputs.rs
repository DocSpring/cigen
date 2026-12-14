//! A step's `trust_inputs:` (`crate::inputs::trust`): a reason, in text, on a `run:` or `uses:`
//! step. A step that calls a command, a cache step and a `- modules:` step
//! (`schema::step_parse`) can't hold one, and neither can `run:`'s own mapping, where it would
//! reach the provider, or anything inside a step (a `uses:` step's `with:`, an `env:`, a command
//! call's parameters). A misspelt one (`trust_input:`) would reach the provider instead of
//! counting, and `vouch:`, which `trust_inputs` replaced, is no key cigen knows: each is an
//! error naming the step. The job's own `trust_inputs:` is a mapping from a key it sets
//! (`env.HOME`) to a reason.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, Job, RunCommand, Step};
use serde_yaml::Value;

/// The key.
const KEY: &str = "trust_inputs";

/// Every misplaced, misspelt or empty `trust_inputs`, and every `vouch`, in the jobs' and the
/// commands' steps, and every job `trust_inputs:` that isn't a mapping of keys to reasons.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        errors.extend(job_error(job, &["workflows", workflow, "jobs", id, KEY]));
        for (list, steps) in super::when_skipped::step_lists(job) {
            for (index, step) in steps.iter().enumerate() {
                let index = index.to_string();
                let mut at = vec!["workflows", workflow, "jobs", id];
                at.extend(list);
                at.push(&index);
                let owner = format!("job `{id}`");
                let error = step_error(config, step, &owner, &index, &at);
                // A stand-in's steps are never read for inputs, so there's nothing to trust.
                let stand_in = (list.first() == Some(&"when_skipped") && trusts(step))
                    .then(|| stand_in_error(&index, &owner, &at));
                errors.extend(error.or(stand_in));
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

/// Whether `step` holds `trust_inputs` beside its `run:` or `uses:`.
fn trusts(step: &Step) -> bool {
    match step {
        Step::Run(run) => run.trust_inputs.is_some(),
        Step::Uses(uses) => uses.trust_inputs.is_some(),
        _ => false,
    }
}

/// The error for a `trust_inputs` on step `index` of `owner`'s `when_skipped:`.
fn stand_in_error(index: &str, owner: &str, at: &[&str]) -> ConfigError {
    ConfigError::new(
        ErrorCode::InvalidValue,
        format!(
            "step {index} of {owner}'s `when_skipped:` has `trust_inputs`, but cigen never reads a \
             stand-in's steps for what the job depends on"
        ),
    )
    .at(at)
    .suggest("Remove `trust_inputs` from the `when_skipped:` step.")
}

/// The keys of a job a `trust_inputs:` may name: a variable an `env:` sets, and the
/// `defaults.run` settings.
fn job_key(key: &str) -> bool {
    key.strip_prefix("env.")
        .is_some_and(|name| !name.is_empty())
        || key == "defaults.run.working-directory"
        || key == "defaults.run.shell"
}

/// What's wrong with `job`'s own `trust_inputs:`, if anything.
fn job_error(job: &Job, at: &[&str]) -> Option<ConfigError> {
    for (key, reason) in &job.trust_inputs {
        if !job_key(key) {
            return Some(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("a job's `trust_inputs` names `{key}`, which isn't a key it can trust"),
                )
                .at(at)
                .suggest(
                    "Name a variable the job's `env:` sets (`env.HOME`), `defaults.run.working-directory` or \
                     `defaults.run.shell`. A step's own `trust_inputs` goes on the step, beside its `run:` or \
                     `uses:`.",
                ),
            );
        }
        if !reason
            .as_str()
            .is_some_and(|reason| !reason.trim().is_empty())
        {
            return Some(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("a job's `trust_inputs` gives `{key}` no reason in text"),
                )
                .at(at)
                .suggest("Say why what it changes is covered by the job's inputs, as in `env.HOME: \"setup writes only files from the inputs there\"`."),
            );
        }
    }
    None
}

/// Whether `key` looks like a misspelling of `trust_inputs`, or is `vouch`.
fn misspelt(key: &str) -> bool {
    key != KEY && (key.starts_with("vouch") || strsim::damerau_levenshtein(key, KEY) <= 2)
}

/// The error for a misspelt key, or for `vouch`.
fn misspelt_error(key: &str, label: &str, at: &[&str]) -> ConfigError {
    let code = if key.starts_with("vouch") {
        ErrorCode::UnknownKey
    } else {
        ErrorCode::InvalidValue
    };
    ConfigError::new(code, format!("{label} has `{key}`, which isn't a key cigen knows"))
        .at(at)
        .suggest("did you mean `trust_inputs`? Without it the step's refusal stands, and the key reaches the provider.")
}

/// A `trust_inputs` key nested inside `step`, or a misspelt one beside its `run:` or `uses:`, if
/// any: only the one beside a `run:` or `uses:` step's own keys counts.
fn nested_error(
    config: &CigenConfig,
    step: &Step,
    label: &str,
    at: &[&str],
) -> Option<ConfigError> {
    let mut value = serde_yaml::to_value(step).ok()?;
    let Value::Mapping(map) = &mut value else {
        return None;
    };
    let misspelling = (map.keys().filter_map(Value::as_str))
        .find(|key| misspelt(key) && !config.commands.contains_key(*key));
    if let Some(key) = misspelling {
        return Some(misspelt_error(key, label, at));
    }
    if matches!(step, Step::Run(_) | Step::Uses(_)) {
        map.remove(KEY);
    }
    if let Some(error) = branch_error(config, map, label, at) {
        return error;
    }
    let inside = map
        .iter()
        .find_map(|(key, item)| Some((key.as_str()?, holds(item)?)))?;
    Some(
        ConfigError::new(
            ErrorCode::InvalidValue,
            format!("{label} has `{}` inside `{}`, where it doesn't count and would reach the provider", inside.1, inside.0),
        )
        .at(at)
        .suggest("Remove it: only `trust_inputs` beside a `run:` or `uses:` step's own keys counts, as in `- run: make` then `trust_inputs: \"<why>\"`."),
    )
}

/// For a CircleCI `when:` or `unless:` step (#768), what's wrong with the steps inside it, each
/// checked as a step of its own, so one beside a `run:` or `uses:` there counts. Its `steps` are
/// taken out of `map`, so the caller checks the rest of the branch (its `condition`) as before.
/// `None` for any other step; `Some(None)` for a branch whose steps are all right.
fn branch_error(
    config: &CigenConfig,
    map: &mut serde_yaml::Mapping,
    label: &str,
    at: &[&str],
) -> Option<Option<ConfigError>> {
    if map.len() != 1 {
        return None;
    }
    let (name, body) = map.iter_mut().next()?;
    let name = (name.as_str())
        .filter(|name| matches!(*name, "when" | "unless"))?
        .to_string();
    let Value::Sequence(steps) = body.as_mapping_mut()?.remove("steps")? else {
        return None;
    };
    for (index, inner) in steps.into_iter().enumerate() {
        let index = index.to_string();
        let mut inner_at = at.to_vec();
        inner_at.extend([name.as_str(), "steps", index.as_str()]);
        let inner_label = format!("the `{name}:` in {label}");
        let error = match serde_yaml::from_value::<Step>(inner) {
            Ok(step) => step_error(config, &step, &inner_label, &index, &inner_at),
            // The step's own problem, which parsing the job reports.
            Err(_) => None,
        };
        if error.is_some() {
            return Some(error);
        }
    }
    let (_, body) = map.iter().next()?;
    Some(holds(body).map(|inside| {
        ConfigError::new(
            ErrorCode::InvalidValue,
            format!("{label} has `{inside}` inside `{name}`, where it doesn't count and would reach the provider"),
        )
        .at(at)
        .suggest("Remove it: only `trust_inputs` beside a `run:` or `uses:` step's own keys counts, as in `- run: make` then `trust_inputs: \"<why>\"`, here or in the `steps:` of a `when:` or `unless:`.")
    }))
}

/// The `trust_inputs` key a mapping inside `value` holds, at any depth, or a `vouch` key where a
/// step's key can be: in a mapping that's an item of a list (a nested step, such as a `when:`'s
/// `steps:`). A `vouch` elsewhere, such as an action's input under `with:`, is the action's.
fn holds(value: &Value) -> Option<&'static str> {
    holds_in(value, false)
}

fn holds_in(value: &Value, listed: bool) -> Option<&'static str> {
    match value {
        Value::Mapping(map) if map.contains_key(KEY) => Some(KEY),
        Value::Mapping(map) if listed && map.contains_key("vouch") => Some("vouch"),
        Value::Mapping(map) => map.values().find_map(|item| holds_in(item, false)),
        Value::Sequence(items) => items.iter().find_map(|item| holds_in(item, true)),
        Value::Tagged(tagged) => holds_in(&tagged.value, listed),
        _ => None,
    }
}

/// What's wrong with `step`'s `trust_inputs`, if anything. `owner` names the job or command it's
/// in.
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
            format!("{label} is {kind}, which can't hold `trust_inputs`"),
        )
        .at(at)
        .suggest(
            "Remove `trust_inputs`: only a `run:` or `uses:` step may hold one. For a command, put it on \
             the step inside the command that cigen refuses.",
        )
    };
    let top = top_error(config, step, &label, at, misplaced);
    top.or_else(|| nested_error(config, step, &label, at))
}

/// What's wrong with the reason `reason` a step gives, if anything.
fn reason_error(reason: Option<&Value>, label: &str, at: &[&str]) -> Option<ConfigError> {
    match reason {
        None => None,
        Some(Value::String(reason)) if !reason.trim().is_empty() => None,
        Some(_) => Some(
            ConfigError::new(
                ErrorCode::InvalidValue,
                format!("{label} has a `trust_inputs` that isn't a reason in text"),
            )
            .at(at)
            .suggest(
                "Say why the step's effects are covered by the job's inputs, as in `trust_inputs: \"links \
                 gems from the image; runs no project file\"`, or remove it.",
            ),
        ),
    }
}

/// What's wrong with the `trust_inputs` beside `step`'s other keys, if anything.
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
                && let Some(key) = (options.extra.keys()).find(|key| *key == KEY || misspelt(key))
            {
                return Some(
                    ConfigError::new(
                        ErrorCode::InvalidValue,
                        format!("{label} has `{key}` inside `run:`, where it would reach the provider"),
                    )
                    .at(at)
                    .suggest("Move it out of `run:`, beside it: `- run: {...}` then `trust_inputs: \"<why>\"`."),
                );
            }
            reason_error(run.trust_inputs.as_ref(), label, at)
        }
        Step::Uses(uses) => reason_error(uses.trust_inputs.as_ref(), label, at),
        Step::RestoreCache { restore_cache } if restore_cache.extra.contains_key(KEY) => {
            Some(misplaced("a `restore_cache` step"))
        }
        Step::SaveCache { save_cache } if save_cache.extra.contains_key(KEY) => {
            Some(misplaced("a `save_cache` step"))
        }
        Step::Custom(Value::Mapping(map)) if map.contains_key(KEY) => {
            // `- trust_inputs: {…}` alone calls a command named `trust_inputs`, if there is one.
            if map.len() == 1 && config.commands.contains_key(KEY) {
                return None;
            }
            let called = map
                .keys()
                .filter_map(Value::as_str)
                .find(|key| *key != KEY)
                .map_or("a step that runs nothing".to_string(), |name| {
                    format!("a step that calls `{name}`")
                });
            Some(misplaced(&called))
        }
        _ => None,
    }
}
