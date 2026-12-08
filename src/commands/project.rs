//! Which config `generate` and `validate` load, and which project they check and write it for
//! (#379, #421). By default the project is the folder that holds the config, so a monorepo
//! package's config is generated for its package wherever cigen runs. `--base-dir` overrides it,
//! for a config kept outside the repository it describes, and then a relative `--config` is read
//! inside it, as `explain` and `hash` read theirs. Without `--config`, the config is found in
//! `--base-dir`, else in the current directory.

pub(super) mod output;

use super::generate::project_root;
use cigen::config::{ConfigError, ErrorCode, find};
use std::path::{Path, PathBuf};

/// The code of the warning about a config CI's checkout of the project won't have.
pub(super) const CONFIG_OUTSIDE: &str = "config_outside_base_dir";

/// How the generated `cigen hash` steps, run in CI's checkout of the project, name the config.
pub(super) struct HashConfig {
    /// The config's path from the project root, or its name when it's outside the project.
    pub file: String,
    /// Why CI's checkout won't have the config, when it won't.
    pub warning: Option<String>,
}

/// How CI names `located`'s config, refusing a config CI would replace with another: one outside
/// the project, where the project has a config of its own at the path the generated `cigen hash`
/// reads, would hash the other config's inputs and skip on changes only this one names.
pub(super) fn hash_config(located: &Located) -> Result<HashConfig, ConfigError> {
    let Located {
        shown,
        config,
        root,
    } = located;
    let flag = |file: &str| {
        cigen::plugin::config_file::config_flag(file)
            .map_err(|error| ConfigError::new(ErrorCode::InvalidFileName, error.to_string()))
    };
    if let Some(file) = config_in_root(config, root) {
        flag(&file)?;
        let warning = links_outside(config, root).then(|| {
            format!(
                "the config `{}` links outside the project `{}`, so CI's checkout of the project has \
                 the link and not the config, and the generated `cigen hash` steps won't find it: \
                 put the config itself in the project",
                shown.display(),
                root.display()
            )
        });
        return Ok(HashConfig { file, warning });
    }
    let name = config
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            ConfigError::new(
                ErrorCode::InvalidFileName,
                format!("the config path `{}` has no file name", shown.display()),
            )
        })?;
    // What `cigen hash [--config <name>] --base-dir .` would load in the project.
    let loaded = if flag(name)?.is_empty() {
        find(root).ok()
    } else {
        let path = root.join(name);
        std::fs::symlink_metadata(&path).is_ok().then_some(path)
    };
    if let Some(other) = loaded {
        return Err(ConfigError::new(
            ErrorCode::ConfigShadowed,
            format!(
                "the config `{}` is outside the project `{}`, so the generated `cigen hash` steps, \
                 which run in CI's checkout of the project, would load `{}` instead: another config, \
                 whose inputs would decide when these jobs skip. Move the config into the project, or \
                 give it a name the project doesn't use",
                shown.display(),
                root.display(),
                other.display()
            ),
        ));
    }
    let warning = format!(
        "the config `{}` is outside the project `{}`, so the generated `cigen hash` steps, which run \
         in CI's checkout of the project, won't find it: copy it to `{}` before CI runs these \
         workflows",
        shown.display(),
        root.display(),
        root.join(name).display()
    );
    Ok(HashConfig {
        file: name.to_string(),
        warning: Some(warning),
    })
}

/// The project's path from the output directory, `/`-separated, where CI runs the generated
/// steps: `.` when they're the same folder, or when the output isn't above the project (a
/// folder to look at, whose files run only once copied to the project).
pub(super) fn project_from_output(root: &Path, output: &Path) -> String {
    let (Ok(root), Ok(output)) = (std::fs::canonicalize(root), std::fs::canonicalize(output))
    else {
        return ".".to_string();
    };
    let parts: Vec<String> = match root.strip_prefix(&output) {
        Ok(inside) => inside
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    };
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

/// The flags of the header's regenerate line, which runs from the output directory. A config in a
/// folder of the project needs `--base-dir` to keep the project, and is then read inside it, so
/// it's named by its path from the project; a config in the project's own folder is named by its
/// path from the output directory. `--output .` when the project isn't the output directory.
pub(super) fn regenerate_flags(config_file: &str, base_dir: &str) -> anyhow::Result<String> {
    use cigen::plugin::config_file::config_flag;
    if base_dir == "." {
        let flag = config_flag(config_file)?;
        return Ok(if config_file.contains('/') {
            format!("{flag} --base-dir .")
        } else {
            flag
        });
    }
    let flags = if config_file.contains('/') {
        format!("{} --base-dir {base_dir}", config_flag(config_file)?)
    } else {
        config_flag(&format!("{base_dir}/{config_file}"))?
    };
    Ok(format!("{flags} --output ."))
}

/// Whether the config inside `root` resolves to somewhere outside it, through a link.
fn links_outside(config: &Path, root: &Path) -> bool {
    match (std::fs::canonicalize(config), std::fs::canonicalize(root)) {
        (Ok(config), Ok(root)) => !config.starts_with(root),
        _ => false,
    }
}

/// A config and the project it's checked and generated for.
pub(super) struct Located {
    /// The config as the user named it, or as it was found: messages show it this way.
    pub shown: PathBuf,
    /// The path to read it from.
    pub config: PathBuf,
    /// The project root: where its files are looked up, and generated files go by default.
    pub root: PathBuf,
}

pub(super) fn locate(
    config: Option<&Path>,
    base_dir: Option<&Path>,
) -> Result<Located, ConfigError> {
    let (shown, config) = match config {
        Some(path) => {
            let read = base_dir.map_or_else(|| path.to_path_buf(), |dir| in_base_dir(dir, path));
            (path.to_path_buf(), read)
        }
        None => {
            let found = find(base_dir.unwrap_or(Path::new(".")))?;
            (found.clone(), found)
        }
    };
    let root = base_dir.map_or_else(|| project_root(&config), Path::to_path_buf);
    Ok(Located {
        shown,
        config,
        root,
    })
}

/// `path` as given when it's absolute or `base_dir` is the current directory (so messages name it
/// as the user wrote it), else inside `base_dir`.
fn in_base_dir(base_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() || base_dir == Path::new(".") {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    }
}

/// The config's path from `root`, `/`-separated, as a generated `cigen hash` in CI's checkout of
/// `root` finds it; `None` when the config isn't inside `root`.
pub(super) fn config_in_root(config: &Path, root: &Path) -> Option<String> {
    // The folder that holds it, resolved, and its own name as given: CI's checkout names a
    // `cigen.yml` that's a symlink by the link's path, wherever it points.
    let folder = match config.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let config = std::fs::canonicalize(folder)
        .ok()?
        .join(config.file_name()?);
    let root = std::fs::canonicalize(root).ok()?;
    let inside = config.strip_prefix(&root).ok()?;
    let parts: Vec<String> = inside
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_project_holds_the_config_and_base_dir_overrides_it() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("repo");
        std::fs::create_dir_all(base.join("packages/x")).unwrap();
        std::fs::write(base.join("packages/x/cigen.yml"), "").unwrap();
        let located = locate(Some(Path::new("packages/x/cigen.yml")), None).unwrap();
        assert_eq!(located.root, PathBuf::from("packages/x"));
        assert_eq!(located.config, PathBuf::from("packages/x/cigen.yml"));
        let located = locate(Some(Path::new("packages/x/cigen.yml")), Some(&base)).unwrap();
        assert_eq!(located.root, base);
        assert_eq!(located.config, base.join("packages/x/cigen.yml"));
        assert_eq!(located.shown, PathBuf::from("packages/x/cigen.yml"));
        let found = locate(None, Some(&base.join("packages/x"))).unwrap();
        assert_eq!(found.config, base.join("packages/x/cigen.yml"));
        assert_eq!(found.root, base.join("packages/x"));
    }

    #[test]
    fn the_config_in_root_is_its_path_from_there() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("repo/ci")).unwrap();
        std::fs::write(dir.path().join("repo/ci/cigen.yml"), "").unwrap();
        std::fs::write(dir.path().join("trial.yml"), "").unwrap();
        let repo = dir.path().join("repo");
        assert_eq!(
            config_in_root(&repo.join("ci/cigen.yml"), &repo).as_deref(),
            Some("ci/cigen.yml")
        );
        assert_eq!(config_in_root(&dir.path().join("trial.yml"), &repo), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_config_that_is_a_symlink_is_named_by_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(dir.path().join("shared.yml"), "").unwrap();
        std::os::unix::fs::symlink(dir.path().join("shared.yml"), repo.join("cigen.yml")).unwrap();
        assert_eq!(
            config_in_root(&repo.join("cigen.yml"), &repo).as_deref(),
            Some("cigen.yml")
        );
    }

    /// An outside config is refused where CI's `cigen hash` would load another one: the found
    /// `cigen.yml` or `.cigen/` for a default name, the same name for any other.
    #[test]
    fn an_outside_config_is_refused_where_ci_would_load_another() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, trial) = (dir.path().join("repo"), dir.path().join("trial"));
        std::fs::create_dir_all(repo.join(".cigen")).unwrap();
        std::fs::create_dir_all(&trial).unwrap();
        std::fs::write(repo.join(".cigen/config.yml"), "").unwrap();
        std::fs::write(repo.join("ci.yml"), "").unwrap();
        for name in ["cigen.yml", "ci.yml", "other.yml"] {
            std::fs::write(trial.join(name), "").unwrap();
        }
        let located = |name: &str| Located {
            shown: trial.join(name),
            config: trial.join(name),
            root: repo.clone(),
        };
        let refused = |name: &str| hash_config(&located(name)).err().map(|error| error.code);
        assert_eq!(refused("cigen.yml"), Some(ErrorCode::ConfigShadowed));
        assert_eq!(refused("ci.yml"), Some(ErrorCode::ConfigShadowed));
        let other = hash_config(&located("other.yml")).unwrap();
        assert_eq!(other.file, "other.yml");
        assert!(other.warning.unwrap().contains("won't find it"));
    }
}
