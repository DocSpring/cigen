//! The project's `package.json` files and their scripts: a package manager runs a script by
//! name, so its scripts are commands, and its names decide what `pnpm <word>` runs.
use super::Reader;
use std::collections::BTreeSet;
use std::path::Path;

pub struct Package {
    /// The file, relative to the root.
    pub relative: String,
    /// Its directory, relative to the root (`""` for the root).
    pub dir: String,
    /// Its scripts, by name; a script that isn't a string is `None`.
    pub scripts: Vec<(String, Option<String>)>,
}

/// Every `package.json` in the project, outside `node_modules` and dot directories, sorted.
pub fn packages(root: &Path) -> anyhow::Result<Vec<Package>> {
    let walk = walkdir::WalkDir::new(root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0 || !(name == "node_modules" || name.starts_with('.'))
        });
    let mut found = Vec::new();
    for entry in walk {
        let entry = entry?;
        if !entry.file_type().is_file() || entry.file_name() != "package.json" {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        let dir = relative
            .strip_suffix("package.json")
            .unwrap_or("")
            .trim_end_matches('/')
            .to_string();
        let scripts = std::fs::read_to_string(entry.path())
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|json| json.get("scripts").cloned());
        let scripts = match scripts {
            Some(serde_json::Value::Object(scripts)) => scripts
                .into_iter()
                .map(|(name, script)| (name, script.as_str().map(str::to_string)))
                .collect(),
            _ => Vec::new(),
        };
        found.push(Package {
            relative,
            dir,
            scripts,
        });
    }
    Ok(found)
}

impl Reader<'_> {
    /// The names of every package's scripts. A project cigen can't walk has none, so every
    /// word a package manager runs counts as a command.
    pub(super) fn package_scripts(&mut self) -> BTreeSet<String> {
        if self.scripts.is_none() {
            let packages = packages(self.root).unwrap_or_default();
            for package in &packages {
                self.visited.insert(package.relative.clone());
            }
            self.scripts = Some(
                packages
                    .into_iter()
                    .flat_map(|package| package.scripts.into_iter().map(|(name, _)| name))
                    .collect(),
            );
        }
        self.scripts.clone().unwrap_or_default()
    }
}
