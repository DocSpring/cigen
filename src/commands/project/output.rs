//! `--output` above the project must be the root of the repository the project is in (#444
//! review): CI checks out the repository and runs the generated steps from its root, where
//! GitHub and CircleCI read their configs, so the steps name the project by its path from there.
//! An output between the two (`--output packages` for `packages/x`), or above the repository
//! (`--output ..`), would give the steps a path that's wrong in CI's checkout.

use cigen::config::{ConfigError, ErrorCode};
use std::path::{Path, PathBuf};

/// Refuses an output directory above the project that isn't its repository's root. A project
/// outside git, or an output that isn't above it, is left as it was.
pub(in crate::commands) fn check(root: &Path, output: &Path) -> Result<(), ConfigError> {
    let (Ok(project), Ok(out)) = (std::fs::canonicalize(root), std::fs::canonicalize(output))
    else {
        return Ok(());
    };
    let above = project
        .strip_prefix(&out)
        .is_ok_and(|inside| inside.components().next().is_some());
    if !above {
        return Ok(());
    }
    let Some(repository) = cigen::git::repository_root(&project) else {
        return Ok(());
    };
    if repository == out {
        return Ok(());
    }
    let fix = shown(&repository);
    Err(ConfigError::new(
        ErrorCode::OutputNotRepositoryRoot,
        format!(
            "`--output {}` is above the project `{}`, but isn't the root of the repository it's in \
             (`{fix}`): CI runs the generated steps from the repository's root, so they would name \
             the project by a path that's wrong there",
            output.display(),
            root.display(),
        ),
    )
    .suggest(format!(
        "Use `--output {fix}`, or leave `--output` out to write into the project."
    )))
}

/// `path` from the current directory when it's inside it, else as it is.
fn shown(path: &Path) -> String {
    let here = std::env::current_dir()
        .ok()
        .and_then(|here| std::fs::canonicalize(here).ok());
    let relative: Option<PathBuf> =
        here.and_then(|here| path.strip_prefix(&here).ok().map(Path::to_path_buf));
    match relative {
        Some(inside) if inside.as_os_str().is_empty() => ".".to_string(),
        Some(inside) => inside.display().to_string(),
        None => path.display().to_string(),
    }
}
