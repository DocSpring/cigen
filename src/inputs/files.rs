//! Files a job's steps name: a word in a run command or an action's inputs that is a path to a
//! file in the project, and every file of a local action.
use anyhow::Result;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Component, Path};

/// Adds every file in the project that a string in `value` names.
pub(super) fn files_named(value: &Value, root: &Path, files: &mut BTreeSet<String>) -> Result<()> {
    match value {
        Value::String(text) => {
            for word in words(text) {
                let Some(relative) = project_path(word) else {
                    continue;
                };
                let path = root.join(&relative);
                if path.is_file() {
                    files.insert(relative);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                files_named(item, root, files)?;
            }
        }
        Value::Object(map) => {
            local_action(map, root, files)?;
            for item in map.values() {
                files_named(item, root, files)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// `uses: ./path/to/action` depends on every file in the action's directory.
fn local_action(map: &Map<String, Value>, root: &Path, files: &mut BTreeSet<String>) -> Result<()> {
    let Some(Value::String(uses)) = map.get("uses") else {
        return Ok(());
    };
    let Some(relative) = uses.strip_prefix("./").and_then(project_path) else {
        return Ok(());
    };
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

#[cfg(test)]
mod tests {
    use super::{project_path, words};

    #[test]
    fn words_split_on_shell_punctuation() {
        let found: Vec<&str> =
            words("FOO=1 ./bin/run --config=ci/a.yml; require('./x.js')").collect();
        assert_eq!(
            found,
            vec![
                "FOO",
                "1",
                "./bin/run",
                "--config",
                "ci/a.yml",
                "require",
                "./x.js"
            ]
        );
    }

    #[test]
    fn paths_stay_inside_the_project() {
        assert_eq!(
            project_path("./scripts/a.sh").as_deref(),
            Some("scripts/a.sh")
        );
        assert_eq!(project_path("/etc/passwd"), None);
        assert_eq!(project_path("../outside"), None);
        assert_eq!(project_path("a/../../b"), None);
    }
}
