//! The texts a narrowed job is searched in for a toolchain's commands (`super::scan`): its
//! steps' strings, the scripts and local actions they name, and the `package.json` scripts it
//! runs.

use super::holds_word;
use crate::schema::Step;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// A file larger than this isn't a script anyone reads.
const LARGEST: u64 = 1024 * 1024;

/// npm's package managers, which run `package.json` scripts by name.
const PACKAGE_MANAGERS: &[&str] = &["bun", "npm", "pnpm", "yarn"];

/// Scripts a package manager runs unasked, on install.
const LIFECYCLE: &[&str] = &["preinstall", "install", "postinstall", "prepare"];

/// Each text with where it's from. `files` are the project files the steps name, relative to
/// `root`.
pub fn gather(
    steps: &[&Step],
    files: &BTreeSet<String>,
    root: &Path,
) -> Result<Vec<(String, String)>> {
    let mut texts = Vec::new();
    for step in steps {
        let mut strings = Vec::new();
        collect(&serde_json::to_value(step)?, &mut strings);
        texts.extend(strings.into_iter().map(|text| ("a step".to_string(), text)));
    }
    for file in files {
        let path = root.join(file);
        // The size of a file the job's inputs already chose.
        let small = path
            .metadata() // tree: see above
            .is_ok_and(|data| data.is_file() && data.len() <= LARGEST); // tree: see above
        if !small || file.ends_with("package.json") {
            continue;
        }
        // A file that isn't text (an image) has no words; a file git can't give is an error.
        if let Some(text) = crate::tree::read(root, Path::new(file))?
            .and_then(|bytes| String::from_utf8(bytes).ok())
        {
            texts.push((format!("`{file}`"), text));
        }
    }
    let runs_packages = texts.iter().any(|(_, text)| {
        PACKAGE_MANAGERS
            .iter()
            .any(|manager| holds_word(text, manager))
    });
    if runs_packages {
        texts.extend(package_scripts(&texts, root)?);
    }
    Ok(texts)
}

/// Every string in `value`, keys included (a CircleCI step is its key).
fn collect(value: &serde_json::Value, strings: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => strings.push(text.clone()),
        serde_json::Value::Array(items) => items.iter().for_each(|item| collect(item, strings)),
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                strings.push(key.clone());
                collect(value, strings);
            }
        }
        _ => {}
    }
}

/// The root `package.json`'s scripts the job runs: those a package manager runs on install,
/// those whose name stands in one of `texts`, and those whose name stands in one of these in
/// turn (`"lint": "yarn lint:js && yarn lint:css"`).
fn package_scripts(texts: &[(String, String)], root: &Path) -> Result<Vec<(String, String)>> {
    let scripts: BTreeMap<String, String> =
        crate::tree::read_to_string(root, Path::new("package.json"))?
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|package| package.get("scripts")?.as_object().cloned())
            .map(|scripts| {
                (scripts.into_iter())
                    .filter_map(|(name, command)| Some((name, command.as_str()?.to_string())))
                    .collect()
            })
            .unwrap_or_default();
    let mut run: BTreeMap<&str, &str> = BTreeMap::new();
    let mut pending: Vec<&str> = texts.iter().map(|(_, text)| text.as_str()).collect();
    for name in LIFECYCLE {
        if let Some((name, command)) = scripts.get_key_value(*name) {
            run.insert(name, command);
            pending.push(command);
        }
    }
    while let Some(text) = pending.pop() {
        let named: Vec<&String> = (scripts.keys())
            .filter(|name| holds_word(text, name))
            .collect();
        // npm runs `prebuild` and `postbuild` around `build`.
        let hooks = named.iter().flat_map(|name| {
            [format!("pre{name}"), format!("post{name}")]
                .into_iter()
                .filter_map(|hook| scripts.get_key_value(&hook))
                .map(|(hook, _)| hook)
        });
        for name in named.iter().copied().chain(hooks) {
            if !run.contains_key(name.as_str()) {
                run.insert(name, &scripts[name]);
                pending.push(&scripts[name]);
            }
        }
    }
    Ok(run
        .into_iter()
        .map(|(name, command)| {
            (
                format!("the `{name}` script of `package.json`"),
                command.to_string(),
            )
        })
        .collect())
}
