//! Calls of a command with `- modules:` that inlining can't put in: one nested in another step
//! (a CircleCI `when:`'s `steps:`), one with a value that isn't a mapping (`- setup: oops`), or
//! one in another command. The command is gone from `commands:` once inlined, so any call left
//! would name a command the generated config doesn't define (#454 review).

use crate::schema::Step;
use serde_yaml::Value;
use std::collections::BTreeSet;

/// The first command of `names` that `steps` call anywhere, nested steps included.
pub(super) fn called<'a>(steps: &[Step], names: &'a BTreeSet<String>) -> Option<&'a str> {
    steps.iter().find_map(|step| {
        let value = serde_yaml::to_value(step).ok()?;
        in_step(&value, names)
    })
}

/// `step` itself calling one of `names`, or a list of steps inside it doing so.
fn in_step<'a>(step: &Value, names: &'a BTreeSet<String>) -> Option<&'a str> {
    let direct = match step {
        Value::String(name) => names.get(name),
        Value::Mapping(mapping) if mapping.len() == 1 => mapping
            .keys()
            .next()
            .and_then(Value::as_str)
            .and_then(|key| names.get(key)),
        _ => None,
    };
    direct.map(String::as_str).or_else(|| in_lists(step, names))
}

/// Each `steps:` list anywhere inside `value`, read as steps.
fn in_lists<'a>(value: &Value, names: &'a BTreeSet<String>) -> Option<&'a str> {
    let Value::Mapping(mapping) = value else {
        return None;
    };
    mapping
        .iter()
        .find_map(|(key, item)| match (key.as_str(), item) {
            (Some("steps"), Value::Sequence(steps)) => {
                steps.iter().find_map(|step| in_step(step, names))
            }
            (_, Value::Mapping(_)) => in_lists(item, names),
            _ => None,
        })
}
