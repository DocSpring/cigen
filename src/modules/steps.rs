//! Building the plain steps a module expands into.
use crate::schema::{
    RestoreCacheDefinition, RunCommand, RunStep, SaveCacheDefinition, Step, UsesStep,
};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// A run step named `name`.
pub fn run(name: &str, command: impl Into<String>) -> Step {
    Step::Run(RunStep {
        run: RunCommand::Command(command.into()),
        name: Some(name.to_string()),
        env: BTreeMap::new(),
        condition: None,
        extra: BTreeMap::new(),
    })
}

/// A GitHub action step: `action` is pinned to a commit, `with` holds its inputs.
pub fn uses(name: &str, action: &str, with: BTreeMap<String, Value>) -> Step {
    Step::Uses(UsesStep {
        name: Some(name.to_string()),
        uses: action.to_string(),
        with,
        condition: None,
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
