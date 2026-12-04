//! The files a Node job's install depends on. npm, pnpm and Yarn walk up from the package for
//! their config and workspace files, so the module hashes them in `path` and in every folder
//! above it, up to the project root.
use crate::modules::in_path;
use anyhow::{Result, bail};
use std::path::Path;

/// Files in `path` and each folder above it.
const CONFIG_FILES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "yarn.lock",
    ".npmrc",
    ".yarnrc",
    ".yarnrc.yml",
    // pnpm checksums its pnpmfile into the lockfile.
    ".pnpmfile.cjs",
    ".pnpmfile.mjs",
    ".yarn/cache/**",
    ".yarn/patches/**",
    ".yarn/plugins/**",
    ".yarn/releases/**",
    "patches/**",
    ".nvmrc",
    ".node-version",
];

/// `path` and every folder above it, ending with the root (`.`).
pub fn dirs_up(path: &str) -> Vec<String> {
    let mut dirs = vec![path.to_string()];
    let mut current = path;
    while current != "." {
        current = match current.rsplit_once('/') {
            Some((parent, _)) => parent,
            None => ".",
        };
        dirs.push(current.to_string());
    }
    dirs
}

/// The patterns for `path`: its config files and every `package.json` under it, the same
/// config files in each folder above it, and `extra` (a custom pnpmfile).
pub fn patterns(path: &str, extra: &[String]) -> Vec<String> {
    let mut patterns = vec![in_path(path, "**/package.json")];
    for dir in dirs_up(path) {
        for file in CONFIG_FILES {
            patterns.push(anchored(&dir, file));
        }
    }
    patterns.extend(extra.iter().cloned());
    patterns.sort();
    patterns.dedup();
    patterns
}

/// `file` in `dir`. A bare name would match at any depth, so a file at the root gets a leading
/// `/`. Packages nested under `path` are covered by `**/package.json`.
fn anchored(dir: &str, file: &str) -> String {
    if dir == "." && file.contains('/') {
        file.to_string()
    } else if dir == "." {
        format!("/{file}")
    } else {
        in_path(dir, file)
    }
}

/// The pnpmfiles named by `pnpmfile` in `pnpm-workspace.yaml` or `.npmrc`, in `path` or a folder
/// above it, relative to the project root.
pub fn custom_pnpmfiles(root: &Path, path: &str) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for dir in dirs_up(path) {
        let workspace = in_path(&dir, "pnpm-workspace.yaml");
        if let Ok(text) = std::fs::read_to_string(root.join(&workspace)) {
            let yaml: serde_yaml::Value = serde_yaml::from_str(&text)
                .map_err(|error| anyhow::anyhow!("`{workspace}` isn't valid YAML: {error}"))?;
            match yaml.get("pnpmfile") {
                None => {}
                Some(serde_yaml::Value::String(file)) => {
                    found.push(resolve(&dir, file, &workspace)?);
                }
                Some(serde_yaml::Value::Sequence(files)) => {
                    for file in files {
                        let Some(file) = file.as_str() else {
                            bail!("`pnpmfile` in `{workspace}` must list paths");
                        };
                        found.push(resolve(&dir, file, &workspace)?);
                    }
                }
                Some(_) => bail!("`pnpmfile` in `{workspace}` must be a path"),
            }
        }
        let npmrc = in_path(&dir, ".npmrc");
        if let Ok(text) = std::fs::read_to_string(root.join(&npmrc)) {
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                if key.trim() == "pnpmfile" {
                    let value = value.trim().trim_matches('"').trim_matches('\'');
                    found.push(resolve(&dir, value, &npmrc)?);
                }
            }
        }
    }
    Ok(found)
}

fn resolve(dir: &str, file: &str, config: &str) -> Result<String> {
    let joined = in_path(dir, file);
    match crate::inputs::project_path(&joined) {
        Some(relative) if !file.contains('$') => Ok(relative),
        _ => bail!(
            "`pnpmfile: {file}` in `{config}` isn't a plain path inside the project, so cigen can't hash it; move the pnpmfile into the project and name it by a relative path"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirs_go_up_to_the_root() {
        assert_eq!(dirs_up("."), ["."]);
        assert_eq!(dirs_up("web"), ["web", "."]);
        assert_eq!(dirs_up("apps/web"), ["apps/web", "apps", "."]);
    }

    #[test]
    fn root_files_are_anchored_above_a_nested_path() {
        let patterns = patterns("apps/web", &[]);
        for expected in [
            "apps/web/**/package.json",
            "apps/web/.npmrc",
            "apps/.npmrc",
            "/.npmrc",
            "/package.json",
            ".yarn/plugins/**",
            "apps/.yarn/releases/**",
        ] {
            assert!(
                patterns.contains(&expected.to_string()),
                "{expected}: {patterns:?}"
            );
        }
    }

    #[test]
    fn a_pnpmfile_outside_the_project_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".npmrc"), "pnpmfile=../hooks.cjs\n").unwrap();
        let error = custom_pnpmfiles(dir.path(), ".").unwrap_err().to_string();
        assert!(
            error.contains("isn't a plain path inside the project"),
            "{error}"
        );
    }
}
