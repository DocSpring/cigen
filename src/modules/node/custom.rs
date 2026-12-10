//! Files the package manager's config names at paths of the project's choosing: a pnpmfile
//! named in `pnpm-workspace.yaml` or `.npmrc`, Yarn's `yarnPath`, plugins, cache and patch
//! folders in `.yarnrc.yml`, and Yarn 1's `yarn-path` in `.yarnrc` (`yarnrc.rs`). They're read
//! in `path` and every folder above it, and from every tracked `.yarnrc.yml` and `.yarnrc` under
//! `path`; each path is relative to the folder of the config that names it.
use crate::modules::in_path;
use crate::modules::paths::dirs_up;
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::path::Path;

/// Input patterns for every such file, relative to the project root.
/// `yarn` says whether the package manager is Yarn, the only one that reads `.yarnrc`.
pub fn custom_inputs(root: &Path, path: &str, yarn: bool) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let above = dirs_up(path);
    for dir in &above {
        pnpm_workspace(root, dir, &mut found)?;
        npmrc(root, dir, &mut found)?;
        yarnrc(root, dir, yarn, &mut found)?;
        if yarn {
            found.extend(super::yarnrc::yarn_path(root, dir)?);
        }
    }
    // And a nested package's Yarn 1 `.yarnrc`, for the same reason.
    let nested = match yarn {
        true => crate::pathspec::list_files(root, &in_path(path, "**/.yarnrc"))?,
        false => Vec::new(),
    };
    crate::tree::prefetch(root, &nested)?;
    for file in nested {
        let file = file.to_string_lossy().replace('\\', "/");
        let dir = file.strip_suffix("/.yarnrc").unwrap_or(".").to_string();
        if !above.contains(&dir) {
            found.extend(super::yarnrc::yarn_path(root, &dir)?);
        }
    }
    // A step can run Yarn inside a nested package, which reads that package's `.yarnrc.yml`.
    let nested = crate::pathspec::list_files(root, &in_path(path, "**/.yarnrc.yml"))?;
    crate::tree::prefetch(root, &nested)?;
    for file in nested {
        let file = file.to_string_lossy().replace('\\', "/");
        let dir = file.strip_suffix("/.yarnrc.yml").unwrap_or(".").to_string();
        if !above.contains(&dir) {
            yarnrc(root, &dir, yarn, &mut found)?;
        }
    }
    found.sort();
    found.dedup();
    Ok(found)
}

fn read_yaml(root: &Path, file: &str) -> Result<Option<Value>> {
    let Some(text) = crate::tree::read_to_string(root, Path::new(file))? else {
        return Ok(None);
    };
    let yaml = serde_yaml::from_str(&text)
        .map_err(|error| anyhow::anyhow!("`{file}` isn't valid YAML: {error}"))?;
    Ok(Some(yaml))
}

fn pnpm_workspace(root: &Path, dir: &str, found: &mut Vec<String>) -> Result<()> {
    let config = in_path(dir, "pnpm-workspace.yaml");
    let Some(yaml) = read_yaml(root, &config)? else {
        return Ok(());
    };
    match yaml.get("pnpmfile") {
        None => {}
        Some(Value::String(file)) => found.push(resolve(dir, file, "pnpmfile", &config)?),
        Some(Value::Sequence(files)) => {
            for file in files {
                let Some(file) = file.as_str() else {
                    bail!("`pnpmfile` in `{config}` must list paths");
                };
                found.push(resolve(dir, file, "pnpmfile", &config)?);
            }
        }
        Some(_) => bail!("`pnpmfile` in `{config}` must be a path"),
    }
    Ok(())
}

fn npmrc(root: &Path, dir: &str, found: &mut Vec<String>) -> Result<()> {
    let config = in_path(dir, ".npmrc");
    let Some(text) = crate::tree::read_to_string(root, Path::new(&config))? else {
        return Ok(());
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() == "pnpmfile" {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            found.push(resolve(dir, value, "pnpmfile", &config)?);
        }
    }
    Ok(())
}

/// `yarn`: the package manager is Yarn, which runs the release `yarnPath` names, so that must
/// be a tracked file in the project (`yarnrc.rs`).
fn yarnrc(root: &Path, dir: &str, yarn: bool, found: &mut Vec<String>) -> Result<()> {
    let config = in_path(dir, ".yarnrc.yml");
    let Some(yaml) = read_yaml(root, &config)? else {
        return Ok(());
    };
    let string = |key: &str| -> Result<Option<String>> {
        match yaml.get(key) {
            None => Ok(None),
            Some(Value::String(value)) => Ok(Some(value.clone())),
            Some(_) => bail!("`{key}` in `{config}` must be a path"),
        }
    };
    // The Yarn binary that runs the install.
    if let Some(file) = string("yarnPath")? {
        if yarn {
            found.extend(super::yarnrc::release(
                root, dir, &file, "yarnPath", &config,
            )?);
        } else {
            found.push(resolve(dir, &file, "yarnPath", &config)?);
        }
    }
    for key in ["cacheFolder", "patchFolder"] {
        if let Some(folder) = string(key)? {
            found.push(format!("{}/**", resolve(dir, &folder, key, &config)?));
        }
    }
    match yaml.get("plugins") {
        None => {}
        Some(Value::Sequence(plugins)) => {
            for plugin in plugins {
                let file = match plugin {
                    Value::String(file) => file.as_str(),
                    Value::Mapping(_) => match plugin.get("path") {
                        Some(Value::String(file)) => file.as_str(),
                        _ => bail!("each plugin in `{config}` needs a `path`"),
                    },
                    _ => bail!("`plugins` in `{config}` must list paths or `{{ path, spec }}`"),
                };
                found.push(resolve(dir, file, "plugins", &config)?);
            }
        }
        Some(_) => bail!("`plugins` in `{config}` must be a list"),
    }
    Ok(())
}

pub(super) fn resolve(dir: &str, file: &str, key: &str, config: &str) -> Result<String> {
    let outside = || {
        anyhow::anyhow!(
            "`{key}: {file}` in `{config}` isn't a plain path inside the project, so cigen can't hash it; move it into the project and name it by a relative path"
        )
    };
    // A drive (`C:/x`) is outside the project too.
    let drive = file.as_bytes().get(1) == Some(&b':') && file.as_bytes()[0].is_ascii_alphabetic();
    if file.is_empty() || file.starts_with(['/', '~']) || file.contains(['$', '\\']) || drive {
        return Err(outside());
    }
    // `..` may climb out of the config's folder, but not out of the project.
    let joined = in_path(dir, file);
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(outside)?;
            }
            part => parts.push(part),
        }
    }
    // The project's root itself.
    if parts.is_empty() {
        return Ok(".".to_string());
    }
    Ok(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, contents) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        dir
    }

    #[test]
    fn yarnrc_paths_are_relative_to_its_folder() {
        let dir = project(&[(
            "web/.yarnrc.yml",
            "yarnPath: .yarn/releases/yarn.cjs\ncacheFolder: ./cache\npatchFolder: ../patches\nplugins:\n  - path: plugins/a.cjs\n  - b.cjs\n",
        )]);
        assert_eq!(
            custom_inputs(dir.path(), "web", false).unwrap(),
            [
                "patches/**",
                "web/.yarn/releases/yarn.cjs",
                "web/b.cjs",
                "web/cache/**",
                "web/plugins/a.cjs",
            ]
        );
    }

    #[test]
    fn a_path_outside_the_project_is_an_error() {
        for (file, contents) in [
            (".npmrc", "pnpmfile=../hooks.cjs\n"),
            (".yarnrc.yml", "yarnPath: /usr/local/yarn.cjs\n"),
            (".yarnrc.yml", "cacheFolder: ~/.yarn/cache\n"),
            (".yarnrc.yml", "cacheFolder: ${YARN_CACHE}\n"),
        ] {
            let dir = project(&[(file, contents)]);
            let error = custom_inputs(dir.path(), ".", true)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("isn't a plain path inside the project"),
                "{contents}: {error}"
            );
        }
    }
}
