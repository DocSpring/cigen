//! The commands a job uses, directly or through other commands.

use crate::schema::{CigenConfig, Job};
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeSet;

/// Commands the job's steps use, directly or through other commands. A step uses a command by
/// naming it, as a string (`- setup_db`) or a key (`- setup_db: {…}`); any string or key that
/// matches a command's name counts, wherever it is in the steps.
pub(super) fn commands_used(config: &CigenConfig, job: &Job) -> Result<BTreeSet<String>> {
    let mut used = BTreeSet::new();
    let mut pending = vec![serde_json::to_value(&job.steps)?];
    while let Some(value) = pending.pop() {
        let mut words = BTreeSet::new();
        strings_and_keys(&value, &mut words);
        for word in words {
            if config.commands.contains_key(&word) && used.insert(word.clone()) {
                pending.push(serde_json::to_value(&config.commands[&word].steps)?);
            }
        }
    }
    Ok(used)
}

fn strings_and_keys(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            out.insert(text.clone());
        }
        Value::Array(items) => items.iter().for_each(|item| strings_and_keys(item, out)),
        Value::Object(map) => {
            for (key, item) in map {
                out.insert(key.clone());
                strings_and_keys(item, out);
            }
        }
        _ => {}
    }
}
