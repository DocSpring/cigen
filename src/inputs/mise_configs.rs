//! Where else mise reads config (#569): beside `mise.toml`, a directory's `.miserc.toml`, the
//! configs `MISE_ENV` selects (`mise.<env>.toml`, `.mise.<env>.local.toml`), and those under
//! `.config/mise/`, `.config/`, `mise/` and `.mise/`, `conf.d/` included. cigen doesn't resolve
//! which environment a step sets, so every environment's config counts. A monorepo task
//! (`mise //server:install`, `mise run //server:test`) reads `server`'s configs from the root,
//! so its directory counts like a step's own (#701); `//...` reaches every directory. They're
//! found in the tree's listing, so no directory is listed with git.

use anyhow::Result;
use std::collections::BTreeSet;
use std::path::Path;

/// Whether `rel`, a path under a directory, is a config mise reads in that directory.
fn is_config(rel: &str) -> bool {
    let toml = |name: &str, stem: &str| {
        name == format!("{stem}.toml")
            || name
                .strip_prefix(&format!("{stem}."))
                .is_some_and(|rest| rest.ends_with(".toml"))
    };
    match rel.split('/').collect::<Vec<_>>().as_slice() {
        [name] => {
            *name == ".miserc.toml"
                || toml(name, "mise")
                || toml(name, ".mise")
                || toml(name, ".rtx")
        }
        [".config", name] => toml(name, "mise"),
        [".config", "mise", name] | ["mise" | ".mise", name] => {
            toml(name, "config") || toml(name, "mise")
        }
        [".config", "mise", "conf.d", name] | ["mise" | ".mise", "conf.d", name] => {
            name.ends_with(".toml")
        }
        _ => false,
    }
}

/// Whether `path`, from the root, is a config or a pin mise reads in some directory.
fn is_anywhere(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts.last().is_some_and(|name| *name == ".tool-versions")
        || (1..=parts.len().min(4)).any(|tail| is_config(&parts[parts.len() - tail..].join("/")))
}

/// The mise configs in the directories `dirs` (from the root; empty for the root itself), or in
/// every directory when `dirs` is None, as paths from the root.
pub(super) fn configs(project_root: &Path, dirs: Option<&BTreeSet<String>>) -> Result<Vec<String>> {
    let in_dirs = |path: &str| match dirs {
        None => is_anywhere(path),
        Some(dirs) => dirs.iter().any(|dir| {
            let rest = if dir.is_empty() {
                Some(path)
            } else {
                path.strip_prefix(dir.as_str())
                    .and_then(|rest| rest.strip_prefix('/'))
            };
            rest.is_some_and(is_config)
        }),
    };
    if let Some(found) = crate::tree::files_matching(project_root, in_dirs)? {
        return Ok(found);
    }
    // Outside a git repository: each directory's configs with fixed names.
    let mut found = Vec::new();
    for dir in dirs.into_iter().flatten() {
        for name in [
            ".miserc.toml",
            ".config/mise.toml",
            ".config/mise/config.toml",
            "mise/config.toml",
            ".mise/config.toml",
        ] {
            let path = if dir.is_empty() {
                name.to_string()
            } else {
                format!("{dir}/{name}")
            };
            if crate::tree::is_file(project_root, Path::new(&path))? {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// The directories mise is sent to in `texts`: `Some` of each `//dir:task` a text that names
/// `mise` holds (empty for `//:task`), as `from_root`, and each `mise -C dir` or `--cd dir`,
/// as `from_step` (from where the step runs); None when one is `//...`, a glob, a variable, or a
/// path out of the project, any of which may reach every directory.
pub(super) fn task_dirs(texts: &[(String, String)]) -> Option<TaskDirs> {
    let mut dirs = TaskDirs::default();
    for (_, text) in texts {
        if !super::narrow::holds_word(text, "mise") {
            continue;
        }
        for command in text.split(['\n', ';', '&', '|', '(', ')']) {
            let words: Vec<&str> = command
                .split(|c: char| c.is_whitespace() || "'\"".contains(c))
                .filter(|word| !word.is_empty())
                .collect();
            for word in &words {
                let Some((dir, _task)) = word
                    .strip_prefix("//")
                    .and_then(|rest| rest.split_once(':'))
                else {
                    continue;
                };
                if dir.contains("...") {
                    return None;
                }
                dirs.from_root.insert(in_project(dir)?);
            }
            // `-C`/`--cd` after a word that runs mise.
            let Some(at) = words
                .iter()
                .position(|word| word.rsplit('/').next() == Some("mise"))
            else {
                continue;
            };
            let mut rest = words[at + 1..].iter();
            while let Some(word) = rest.next() {
                let value = match *word {
                    "-C" | "--cd" => rest.next().copied(),
                    _ => word
                        .strip_prefix("--cd=")
                        .or_else(|| word.strip_prefix("-C").filter(|value| !value.is_empty())),
                };
                if let Some(value) = value {
                    dirs.from_step.insert(in_project(value)?);
                } else if matches!(*word, "-C" | "--cd") {
                    return None;
                }
            }
        }
    }
    Some(dirs)
}

/// The directories [`task_dirs`] found.
#[derive(Default)]
pub(super) struct TaskDirs {
    /// From the project's root (`//dir:task`).
    pub from_root: BTreeSet<String>,
    /// From where the step runs (`mise -C dir`).
    pub from_step: BTreeSet<String>,
}

/// `dir` from where it's read, `.`, `./` and a trailing `/` dropped (empty for that directory
/// itself): None for a glob, a variable, `~`, an absolute path or one that climbs out.
fn in_project(dir: &str) -> Option<String> {
    if dir.contains(['*', '?', '[', '{', '$', '`', '~']) || dir.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in dir.split('/') {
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

/// The environment variables that send mise to another config or tool-versions file (#934).
const SETTINGS: [&str; 5] = [
    "MISE_CONFIG_FILE",
    "MISE_CONFIG_DIR",
    "MISE_DEFAULT_CONFIG_FILENAME",
    "MISE_OVERRIDE_CONFIG_FILENAMES",
    "MISE_OVERRIDE_TOOL_VERSIONS_FILENAMES",
];

/// What [`SETTINGS`] the job sets add: config files and directories to hash, and why one can't
/// be placed.
#[derive(Default)]
pub(super) struct Settings {
    pub files: BTreeSet<String>,
    pub patterns: BTreeSet<String>,
    pub unplaced: Vec<String>,
}

/// The values the job gives each of [`SETTINGS`]: in its `env:`, a step's `env:`, or a step's
/// text (`MISE_CONFIG_FILE=ci.toml mise install`, `export MISE_CONFIG_DIR=ci`). A text that names
/// one other than as `NAME=<literal>` gives it a value cigen can't see (None).
fn setting_values(
    job_env: &std::collections::BTreeMap<String, String>,
    steps: &[&crate::schema::Step],
    texts: &[(String, String)],
) -> Vec<(&'static str, Option<String>)> {
    let mut values = Vec::new();
    for name in SETTINGS {
        values.extend(job_env.get(name).map(|value| (name, Some(value.clone()))));
        for step in steps {
            let crate::schema::Step::Run(run) = step else {
                continue;
            };
            values.extend(run.env.get(name).map(|value| (name, Some(value.clone()))));
            if let crate::schema::RunCommand::Options(options) = &run.run {
                values.extend(
                    options
                        .env
                        .get(name)
                        .map(|value| (name, Some(value.clone()))),
                );
            }
        }
        for (_, text) in texts {
            let mut rest = text.as_str();
            while let Some(at) = rest.find(name) {
                let before = rest[..at].chars().next_back();
                let after = &rest[at + name.len()..];
                rest = after;
                if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                    continue;
                }
                if after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                    continue;
                }
                let value = after.strip_prefix('=').and_then(|value| {
                    let value = value
                        .split(|c: char| c.is_whitespace() || ";&|)".contains(c))
                        .next()
                        .unwrap_or_default();
                    let unquoted = value.trim_matches(['"', '\'']);
                    (!unquoted.contains(['$', '`', '"', '\''])).then(|| unquoted.to_string())
                });
                values.push((name, value));
            }
        }
    }
    values
}

/// What the job's [`SETTINGS`] send mise to, in the directories `dirs` (from the root; the root
/// itself is empty): a literal path inside the project is hashed, and any other value makes the
/// hash a value used once.
pub(super) fn settings(
    project_root: &Path,
    job_env: &std::collections::BTreeMap<String, String>,
    steps: &[&crate::schema::Step],
    texts: &[(String, String)],
    dirs: &BTreeSet<String>,
) -> Result<Settings> {
    let mut found = Settings::default();
    for (name, value) in setting_values(job_env, steps, texts) {
        let unplaced = |value: &str| {
            format!(
                "`{name}` sends mise to a config cigen can't place in the project (`{value}`), \
                 so its content can change while the hash holds"
            )
        };
        let Some(value) = value else {
            found.unplaced.push(unplaced("a value cigen can't see"));
            continue;
        };
        // A list of file names, looked up in each directory mise reads config in.
        let names: Vec<&str> = match name {
            "MISE_CONFIG_FILE" | "MISE_CONFIG_DIR" => vec![value.as_str()],
            _ => value
                .split([':', ','])
                .filter(|name| !name.is_empty())
                .collect(),
        };
        for path in names {
            let Some(placed) = in_project(path).filter(|placed| !placed.is_empty()) else {
                found.unplaced.push(unplaced(path));
                continue;
            };
            match name {
                "MISE_CONFIG_DIR" => {
                    if crate::tree::is_dir(project_root, Path::new(&placed))? {
                        found.patterns.insert(format!("{placed}/**"));
                    }
                }
                "MISE_CONFIG_FILE" => {
                    if crate::tree::is_file(project_root, Path::new(&placed))? {
                        found.files.insert(placed);
                    }
                }
                _ => {
                    for dir in dirs {
                        let file = if dir.is_empty() {
                            placed.clone()
                        } else {
                            format!("{dir}/{placed}")
                        };
                        if crate::tree::is_file(project_root, Path::new(&file))? {
                            found.files.insert(file);
                        }
                    }
                }
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::{is_anywhere, is_config, task_dirs};

    #[test]
    fn each_config_mise_reads_is_one() {
        for config in [
            "mise.toml",
            ".mise.toml",
            "mise.local.toml",
            "mise.ci.toml",
            ".mise.ci.local.toml",
            ".miserc.toml",
            ".rtx.toml",
            ".config/mise.toml",
            ".config/mise.ci.toml",
            ".config/mise/config.toml",
            ".config/mise/config.ci.toml",
            ".config/mise/mise.toml",
            ".config/mise/conf.d/tools.toml",
            "mise/config.toml",
            ".mise/config.local.toml",
            "mise/conf.d/a.toml",
        ] {
            assert!(is_config(config), "{config}");
            assert!(is_anywhere(&format!("a/b/{config}")), "{config}");
        }
        for other in [
            "mise.lock",
            "misery.toml",
            "src/mise.toml",
            ".config/other.toml",
            "mise/x.toml",
        ] {
            assert!(!is_config(other), "{other}");
        }
        assert!(is_anywhere("a/.tool-versions"));
        assert!(!is_anywhere("a/b/misery.toml"));
    }

    #[test]
    fn a_monorepo_task_names_its_directory() {
        let texts = |text: &str| vec![(String::new(), text.to_string())];
        let dirs = |text: &str| {
            task_dirs(&texts(text)).map(|dirs| dirs.from_root.into_iter().collect::<Vec<_>>())
        };
        assert_eq!(dirs("mise //server:install").unwrap(), ["server"]);
        assert_eq!(
            dirs("mise run //apps/web:test && mise //:lint").unwrap(),
            ["", "apps/web"]
        );
        assert_eq!(dirs("mise run '//server:build'").unwrap(), ["server"]);
        assert_eq!(dirs("echo //server:install").unwrap(), Vec::<String>::new());
        assert_eq!(dirs("mise run //...:test"), None);
        assert_eq!(dirs("mise run //apps/*:test"), None);
        assert_eq!(dirs("mise run //../x:test"), None);
    }

    #[test]
    fn mise_sent_to_a_directory_names_it() {
        let texts = |text: &str| vec![(String::new(), text.to_string())];
        let dirs = |text: &str| {
            task_dirs(&texts(text)).map(|dirs| dirs.from_step.into_iter().collect::<Vec<_>>())
        };
        for text in [
            "mise -C server run test",
            "mise --cd server install",
            "mise --cd=./server/ install",
            "mise -Cserver install",
            "cd x && ~/.local/bin/mise -C server run test",
        ] {
            assert_eq!(dirs(text).unwrap(), ["server"], "{text}");
        }
        assert_eq!(dirs("mise -C . install").unwrap(), [""]);
        // `-C` given to another program on its own line isn't mise's.
        assert_eq!(
            dirs("mise install\nmake -C build").unwrap(),
            Vec::<String>::new()
        );
        for text in [
            "mise -C \"$DIR\" install",
            "mise --cd /opt/app install",
            "mise -C ~/app install",
            "mise -C ../elsewhere install",
            "mise -C apps/* install",
            "mise install -C",
        ] {
            assert_eq!(dirs(text), None, "{text}");
        }
    }
}
