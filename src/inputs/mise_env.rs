//! The files a mise config's `[env]` directives load (#569): `_.file` (a dotenv, JSON, YAML or
//! TOML file of variables), `_.source` (a script mise sources) and `_.path` (directories mise
//! puts on `PATH`). mise reads them whenever it sets up a command's environment, so they're
//! the job's inputs wherever the config is. A `_.file` or `_.source` cigen can't place (a
//! template other than `{{config_root}}`, a variable, `~` or a path outside the project) makes
//! the hash a value used once, since its contents set the job's environment. A `_.path`
//! directory outside the project (`{{env.HOME}}/.cargo/bin`, `/opt/x/bin`) is the machine's,
//! like the image's tools, and isn't hashed.

use anyhow::Result;
use std::collections::BTreeSet;
use std::path::Path;

/// The mise configs whose `[env]` is read: the shared pins that are TOML, in any directory.
pub(super) const CONFIGS: [&str; 4] = [
    "mise.toml",
    ".mise.toml",
    "mise.local.toml",
    ".mise.local.toml",
];

/// What a config's `[env]` directives load: files and directories to hash, and why a path
/// can't be placed.
#[derive(Default)]
pub(super) struct Loaded {
    pub files: BTreeSet<String>,
    pub patterns: BTreeSet<String>,
    pub unplaced: Vec<String>,
}

/// Reads the `[env]` directives of the mise config at `config` (a path from the root).
pub(super) fn read(project_root: &Path, config: &str, loaded: &mut Loaded) -> Result<()> {
    let Some(bytes) = crate::tree::read(project_root, Path::new(config))? else {
        return Ok(());
    };
    // A config mise can't parse fails the command that loads it.
    let Ok(table) = toml::from_str::<toml::Table>(&String::from_utf8_lossy(&bytes)) else {
        return Ok(());
    };
    let dir = config.rsplit_once('/').map_or("", |(dir, _)| dir);
    let envs: Vec<&toml::Value> = match table.get("env") {
        Some(toml::Value::Array(items)) => items.iter().collect(),
        Some(env) => vec![env],
        None => Vec::new(),
    };
    for env in envs {
        let Some(directives) = env.get("_") else {
            continue;
        };
        for (key, is_dir) in [("file", false), ("source", false), ("path", true)] {
            for path in paths(directives.get(key)) {
                match placed(dir, &path) {
                    // The config's own directory at the root: the whole project.
                    Some(placed) if placed.is_empty() => {
                        if is_dir {
                            loaded.patterns.insert("**".to_string());
                        }
                    }
                    Some(placed) => {
                        let tree = Path::new(&placed);
                        if is_dir && crate::tree::is_dir(project_root, tree)? {
                            loaded.patterns.insert(format!("{placed}/**"));
                        } else if crate::tree::is_file(project_root, tree)? {
                            loaded.files.insert(placed);
                        }
                    }
                    // A directory outside the project is the machine's.
                    None if is_dir => {}
                    None => loaded.unplaced.push(format!(
                        "`{config}` loads `_.{key} = \"{path}\"`, which cigen can't place in the \
                         project, so its content can change while the hash holds"
                    )),
                }
            }
        }
    }
    Ok(())
}

/// The paths a directive's value names: a string, a table with `path`, or a list of either.
fn paths(value: Option<&toml::Value>) -> Vec<String> {
    match value {
        Some(toml::Value::String(path)) => vec![path.clone()],
        Some(toml::Value::Table(table)) => paths(table.get("path")),
        Some(toml::Value::Array(items)) => {
            items.iter().flat_map(|item| paths(Some(item))).collect()
        }
        _ => Vec::new(),
    }
}

/// `path`, as mise reads it from a config in `dir`, from the project's root (empty for the root
/// itself): None for one cigen can't place.
fn placed(dir: &str, path: &str) -> Option<String> {
    let path = match config_root(path) {
        Some(rest) => format!(".{rest}"),
        None => path.to_string(),
    };
    if path.contains(['{', '$', '~']) || path.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// What follows a leading `{{config_root}}`, with any spaces inside the braces (Tera allows
/// `{{ config_root }}`).
fn config_root(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("{{")?.trim_start();
    let rest = rest.strip_prefix("config_root")?.trim_start();
    rest.strip_prefix("}}")
}

#[cfg(test)]
mod tests {
    use super::{paths, placed};

    #[test]
    fn a_path_is_placed_from_its_configs_directory() {
        assert_eq!(placed("", ".env").as_deref(), Some(".env"));
        assert_eq!(placed("web", "./.env").as_deref(), Some("web/.env"));
        assert_eq!(
            placed("web", "../shared/env.sh").as_deref(),
            Some("shared/env.sh")
        );
        assert_eq!(placed("", "{{config_root}}/bin").as_deref(), Some("bin"));
        assert_eq!(placed("", "{{ config_root }}/bin").as_deref(), Some("bin"));
        assert_eq!(
            placed("web", "{{  config_root}}/bin").as_deref(),
            Some("web/bin")
        );
        // The config's own directory.
        for own in [".", "./", "{{config_root}}", "{{ config_root }}/"] {
            assert_eq!(placed("", own).as_deref(), Some(""), "{own}");
            assert_eq!(placed("web", own).as_deref(), Some("web"), "{own}");
        }
        for unplaced in [
            "{{env.HOME}}/x",
            "$HOME/.env",
            "~/.env",
            "/etc/env",
            "../x",
            "{{ config_rooty }}/x",
        ] {
            assert_eq!(placed("", unplaced), None, "{unplaced}");
        }
    }

    #[test]
    fn a_directive_names_paths_in_each_form() {
        let value: toml::Table = toml::from_str(
            "a = '.env'\nb = ['.env', '.env.ci']\nc = { path = '.env', redact = true }\n\
             d = [{ path = '.env' }, 'x.json']",
        )
        .unwrap();
        assert_eq!(paths(value.get("a")), [".env"]);
        assert_eq!(paths(value.get("b")), [".env", ".env.ci"]);
        assert_eq!(paths(value.get("c")), [".env"]);
        assert_eq!(paths(value.get("d")), [".env", "x.json"]);
    }
}
