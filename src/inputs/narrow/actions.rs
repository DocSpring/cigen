//! GitHub actions in a narrowed job: known actions by name, local composite actions by their
//! steps, and anything else is opaque.
use super::read_run;
use crate::inputs::shell::{Reader, Seen, StepDir};
use serde_yaml::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// GitHub actions cigen knows: `None` reads no toolchain's files, `Some` sets one up.
const KNOWN_ACTIONS: &[(&str, Option<&str>)] = &[
    ("actions/cache", None),
    ("actions/cache/restore", None),
    ("actions/cache/save", None),
    ("actions/checkout", None),
    ("actions/download-artifact", None),
    ("actions/upload-artifact", None),
    ("actions-rust-lang/setup-rust-toolchain", Some("rust")),
    ("actions/setup-go", Some("go")),
    ("actions/setup-java", Some("java")),
    ("actions/setup-node", Some("node")),
    ("actions/setup-python", Some("python")),
    ("dtolnay/rust-toolchain", Some("rust")),
    ("oven-sh/setup-bun", Some("node")),
    ("pnpm/action-setup", Some("node")),
    ("ruby/setup-ruby", Some("ruby")),
    ("Swatinem/rust-cache", Some("rust")),
];

/// A GitHub action: known ones by name, a local composite action by its steps.
pub(super) fn read_action(
    reader: &mut Reader,
    uses: &str,
    root: &Path,
    visited: &mut BTreeSet<String>,
) {
    if let Some(local) = uses.strip_prefix("./") {
        return read_local_action(reader, local, root, visited);
    }
    let name = uses.split('@').next().unwrap_or(uses);
    match KNOWN_ACTIONS.iter().find(|(known, _)| *known == name) {
        Some((_, None)) => {}
        Some((_, Some(family))) => reader
            .seen
            .push(Seen::Family(family, format!("the `{name}` action"))),
        None => reader.opaque(format!("the `{name}` action, which cigen can't see into")),
    }
}

fn read_local_action(reader: &mut Reader, path: &str, root: &Path, visited: &mut BTreeSet<String>) {
    if !visited.insert(path.to_string()) {
        return;
    }
    let definition = ["action.yml", "action.yaml"]
        .iter()
        .map(|file| root.join(path).join(file))
        .find(|file| file.is_file())
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| serde_yaml::from_str::<Value>(&text).ok());
    let runs = definition.as_ref().and_then(|action| action.get("runs"));
    let composite = runs
        .and_then(|runs| runs.get("using"))
        .and_then(Value::as_str)
        == Some("composite");
    let Some(Value::Sequence(steps)) = runs
        .and_then(|runs| runs.get("steps"))
        .filter(|_| composite)
    else {
        return reader.opaque(format!(
            "the local action `./{path}`, which isn't a composite action"
        ));
    };
    let origin = format!("the local action `./{path}`");
    for step in steps {
        if let (Some(Value::String(run)), Value::Mapping(map)) = (step.get("run"), step) {
            let keys = map
                .iter()
                .filter_map(|(key, value)| Some((key.as_str()?.to_string(), value.clone())))
                .collect();
            read_run(reader, run, &origin, &keys, StepDir::Root);
        } else if let Some(Value::String(uses)) = step.get("uses") {
            read_action(reader, uses, root, visited);
        }
    }
}
