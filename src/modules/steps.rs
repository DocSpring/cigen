//! Building the plain steps a module expands into.
use crate::schema::{
    RestoreCacheDefinition, RunCommand, RunStep, SaveCacheDefinition, Step, UsesStep,
};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `actions/cache/restore` and `actions/cache/save` v6.1.0.
pub const CACHE_RESTORE: &str = crate::actions::CACHE_RESTORE;
pub const CACHE_SAVE: &str = crate::actions::CACHE_SAVE;

/// A run step named `name`.
pub fn run(name: &str, command: impl Into<String>) -> Step {
    Step::Run(RunStep {
        run: RunCommand::Command(command.into()),
        name: Some(name.to_string()),
        env: BTreeMap::new(),
        condition: None,
        trust_inputs: None,
        extra: BTreeMap::new(),
    })
}

/// A run step named `name` with `env`: a GitHub expression its command needs goes there, and
/// the command reads it as `"$VAR"`, never pasted into the script (zizmor's
/// `template-injection`, #584).
pub fn run_with_env(name: &str, env: BTreeMap<String, String>, command: impl Into<String>) -> Step {
    let mut step = run(name, command);
    if let Step::Run(run) = &mut step {
        run.env = env;
    }
    step
}

/// A GitHub action step: `action` is pinned to a commit, `with` holds its inputs.
pub fn uses(name: &str, action: &str, with: BTreeMap<String, Value>) -> Step {
    Step::Uses(UsesStep {
        name: Some(name.to_string()),
        uses: action.to_string(),
        with,
        condition: None,
        trust_inputs: None,
        extra: BTreeMap::new(),
    })
}

/// A CircleCI `restore_cache` that tries each key in turn.
pub fn restore_cache(name: &str, keys: Vec<String>) -> Step {
    Step::RestoreCache {
        restore_cache: RestoreCacheDefinition {
            name: Some(name.to_string()),
            key: None,
            keys,
            restore_keys: Vec::new(),
            extra: BTreeMap::new(),
        },
    }
}

/// A CircleCI `save_cache` of `paths` under `key`.
pub fn save_cache(name: &str, key: String, paths: Vec<String>) -> Step {
    Step::SaveCache {
        save_cache: SaveCacheDefinition {
            name: Some(name.to_string()),
            key: Some(key),
            paths,
            extra: BTreeMap::new(),
        },
    }
}

/// The `with` of an `actions/cache` step (or its halves): `path`, `key` and, for a restore, the
/// prefix it falls back to.
pub fn cache_with(
    path: &str,
    key: String,
    restore_prefix: Option<String>,
) -> BTreeMap<String, Value> {
    let mut with = BTreeMap::new();
    with.insert("path".to_string(), Value::from(path));
    with.insert("key".to_string(), Value::from(key));
    if let Some(prefix) = restore_prefix {
        with.insert("restore-keys".to_string(), Value::from(prefix));
    }
    with
}

/// `step` with a GitHub step `id`. Only run and uses steps take one.
pub fn with_id(mut step: Step, id: &str) -> Step {
    let extra = match &mut step {
        Step::Run(run) => &mut run.extra,
        Step::Uses(uses) => &mut uses.extra,
        _ => unreachable!("only run and uses steps take a GitHub step id"),
    };
    extra.insert("id".to_string(), id.into());
    step
}

/// `step` with a GitHub `if:`. Only run and uses steps take one.
pub fn with_condition(mut step: Step, condition: &str) -> Step {
    match &mut step {
        Step::Run(run) => run.condition = Some(condition.to_string()),
        Step::Uses(uses) => uses.condition = Some(condition.to_string()),
        _ => unreachable!("only run and uses steps take a GitHub `if:`"),
    }
    step
}

/// A GitHub step id: `base`, suffixed with `path` when it isn't `.`, so modules for two paths in
/// one job don't share one. Each character outside `[A-Za-z0-9-]` gets its own escape, so two
/// paths never map to the same id.
pub fn step_id(base: &str, path: &str) -> String {
    if path == "." {
        return base.to_string();
    }
    let mut id = format!("{base}_");
    for c in path.chars() {
        match c {
            '_' => id.push_str("__"),
            '/' => id.push_str("_s"),
            '.' => id.push_str("_d"),
            '+' => id.push_str("_p"),
            c => id.push(c),
        }
    }
    id
}
