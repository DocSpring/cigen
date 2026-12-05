//! The files a job's steps name: any word that is a path to a project file, and every file of a
//! local action (`uses: ./path`). A path in a submodule counts the submodule, by its pin.

use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Component, Path};

/// Where step paths are looked up: the project, and its submodules (relative to it).
pub(super) struct Named<'a> {
    pub root: &'a Path,
    pub submodules: Vec<String>,
}

impl Named<'_> {
    /// The submodule `relative` is, or is inside, if any.
    fn submodule_holding(&self, relative: &str) -> Option<&String> {
        self.submodules.iter().find(|submodule| {
            relative
                .strip_prefix(submodule.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }
}

/// Adds every file in the project that a string in `value` names.
pub(super) fn files_named(
    value: &Value,
    named: &Named,
    files: &mut BTreeSet<String>,
) -> Result<()> {
    match value {
        Value::String(text) => {
            for word in words(text) {
                let Some(relative) = project_path(word) else {
                    continue;
                };
                // A file inside a submodule counts by the submodule's pin, as git tracks it,
                // whether the submodule is checked out or not (generated CI doesn't check it out).
                if let Some(submodule) = named.submodule_holding(&relative) {
                    files.insert(submodule.clone());
                } else if named.root.join(&relative).is_file() {
                    files.insert(relative);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                files_named(item, named, files)?;
            }
        }
        Value::Object(map) => {
            local_action(map, named, files)?;
            for item in map.values() {
                files_named(item, named, files)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// `uses: ./path/to/action` depends on every file in the action's directory.
fn local_action(
    map: &Map<String, Value>,
    named: &Named,
    files: &mut BTreeSet<String>,
) -> Result<()> {
    let Some(Value::String(uses)) = map.get("uses") else {
        return Ok(());
    };
    let Some(relative) = uses.strip_prefix("./").and_then(project_path) else {
        return Ok(());
    };
    // An action in a submodule counts by its pin, checked out or not.
    if let Some(submodule) = named.submodule_holding(&relative) {
        files.insert(submodule.clone());
        return Ok(());
    }
    let root = named.root;
    let dir = root.join(&relative);
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in walkdir::WalkDir::new(&dir).sort_by_file_name() {
        let entry = entry?;
        if entry.file_type().is_file() {
            let path = entry.path().strip_prefix(root)?;
            files.insert(path.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// The words of a step's text: split on whitespace, quotes and shell punctuation, so
/// `FOO=1 ./bin/run --config=ci/a.yml` gives `./bin/run` and `ci/a.yml`.
pub(super) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "'\"`;|&()<>=,{}[]".contains(c))
        .filter(|word| !word.is_empty())
}

/// A word as a path inside the project, or None for absolute paths and paths that leave it.
pub(crate) fn project_path(word: &str) -> Option<String> {
    let path = Path::new(word.strip_prefix("./").unwrap_or(word));
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
