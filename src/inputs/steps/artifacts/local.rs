//! The upload steps of a local action, read from the project. A composite action's `run:` steps
//! can't upload an artifact (the runtime token reaches only actions), and a remote action it uses
//! is read as one a job uses (`outside.rs`), so its upload steps and the local actions it uses
//! are all it may upload by. Any other kind of action (JavaScript, Docker) may call
//! `@actions/artifact` itself.

use crate::schema::Job;
use serde_json::{Map, Value};
use std::path::Path;

/// How deep local actions using local actions are read.
const DEPTH: usize = 8;

/// The upload steps of the local action `uses` names (`./.github/actions/x`), in the project at
/// `root`, with those of the local actions it uses: `None` when cigen can't read them all (no
/// action file, an action that isn't composite, a path out of the project, too deep), since such
/// an action may upload any name.
pub(super) fn local_uploads(
    root: &Path,
    uses: &str,
    depth: usize,
) -> Option<Vec<Map<String, Value>>> {
    let relative = uses.trim().strip_prefix("./")?.trim_end_matches('/');
    let relative = crate::inputs::paths::project_path(relative)?;
    if depth >= DEPTH {
        return None;
    }
    let mut text = None;
    for name in ["action.yml", "action.yaml"] {
        text = crate::tree::read_to_string(root, &Path::new(&relative).join(name)).ok()?;
        if text.is_some() {
            break;
        }
    }
    let metadata: Value = serde_yaml::from_str(&text?).ok()?;
    let runs = metadata.get("runs")?;
    if runs.get("using").and_then(Value::as_str) != Some("composite") {
        return None;
    }
    let mut found = Vec::new();
    for step in runs
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(map) = step.as_object() else {
            continue;
        };
        let Some(uses) = map.get("uses").and_then(Value::as_str) else {
            continue;
        };
        if uses.trim().starts_with("./") {
            found.extend(local_uploads(root, uses, depth + 1)?);
        } else if super::outside::upload_action(uses).is_some() {
            found.push(map.clone());
        }
    }
    Some(found)
}

/// The local action `uses` names in `job`, as a path in the project: a job whose checkout goes to
/// `path: src` runs `./src/x` from the project's `x`. A checkout of another repository is left as
/// written: its actions aren't the project's.
pub(super) fn in_checkout(uses: &str, job: &Job) -> String {
    let checkout = job.checkout.as_ref();
    let text = |key: &str| {
        checkout
            .and_then(|checkout| checkout.get(key))
            .and_then(serde_yaml::Value::as_str)
    };
    let local = uses.trim();
    let (Some(path), None) = (text("path"), text("repository")) else {
        return local.to_string();
    };
    let path = path.trim().trim_start_matches("./").trim_end_matches('/');
    match local
        .strip_prefix("./")
        .and_then(|rest| rest.strip_prefix(path))
    {
        Some(rest) if !path.is_empty() && rest.starts_with('/') => format!(".{rest}"),
        _ => local.to_string(),
    }
}
