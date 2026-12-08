//! Which config `generate` and `validate` load, and which project they check and write it for
//! (#379, #421). By default the project is the folder that holds the config, so a monorepo
//! package's config is generated for its package wherever cigen runs. `--base-dir` overrides it,
//! for a config kept outside the repository it describes, and then a relative `--config` is read
//! inside it, as `explain` and `hash` read theirs. Without `--config`, the config is found in
//! `--base-dir`, else in the current directory.

use super::generate::project_root;
use cigen::config::{ConfigError, find};
use std::path::{Path, PathBuf};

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
}
