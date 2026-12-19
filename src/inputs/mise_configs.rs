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

/// The directories the monorepo tasks in `texts` run in: `Some` of each `//dir:task` a text
/// that names `mise` holds (empty for `//:task`), or None when one is `//...`, which reaches
/// every directory.
pub(super) fn task_dirs(texts: &[(String, String)]) -> Option<BTreeSet<String>> {
    let mut dirs = BTreeSet::new();
    for (_, text) in texts {
        if !super::narrow::holds_word(text, "mise") {
            continue;
        }
        for word in text.split(|c: char| c.is_whitespace() || "'\";&|()".contains(c)) {
            let Some((dir, _task)) = word
                .strip_prefix("//")
                .and_then(|rest| rest.split_once(':'))
            else {
                continue;
            };
            if dir.contains("...") || dir.contains(['*', '?', '{', '$']) {
                return None;
            }
            dirs.insert(dir.trim_end_matches('/').to_string());
        }
    }
    Some(dirs)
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
        let dirs =
            |text: &str| task_dirs(&texts(text)).map(|dirs| dirs.into_iter().collect::<Vec<_>>());
        assert_eq!(dirs("mise //server:install").unwrap(), ["server"]);
        assert_eq!(
            dirs("mise run //apps/web:test && mise //:lint").unwrap(),
            ["", "apps/web"]
        );
        assert_eq!(dirs("mise run '//server:build'").unwrap(), ["server"]);
        assert_eq!(dirs("echo //server:install").unwrap(), Vec::<String>::new());
        assert_eq!(dirs("mise run //...:test"), None);
        assert_eq!(dirs("mise run //apps/*:test"), None);
    }
}
