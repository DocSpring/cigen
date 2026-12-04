//! The config each replayed commit is hashed with: one given with `--config`, or the commit's
//! own.

use crate::config::{self, ConfigErrors};
use crate::schema::CigenConfig;
use anyhow::{Result, bail};
use std::path::Path;

/// Loads the config given with `--config`, checked against the replayed repository's working
/// tree, so a mistake fails before any commit is replayed. It must generate for GitHub: only
/// GitHub workflows skip jobs today. Its jobs stand in at a commit its modules don't fit.
pub(super) fn check_fixed(path: &Path, repo: &Path) -> Result<CigenConfig> {
    let config = config::load_for(path, repo).map_err(|errors| config_error(path, errors))?;
    if !config.providers.iter().any(|provider| provider == "github") {
        bail!(
            "the config at {} has no GitHub provider (`provider: {}`). Only GitHub workflows skip \
             jobs today: CircleCI's skipping can't run end to end yet (STATUS known problem 13), \
             so there's nothing to estimate. Add `github` to `provider:` to model its workflows.",
            path.display(),
            config.providers.join(", ")
        );
    }
    Ok(config)
}

/// The config given with `--config`, at one commit checked out at `root`: its modules are
/// checked against that commit's files (a `Cargo.toml` the rust module needs may come and go).
/// `Broken` means they don't fit this commit.
pub(super) fn fixed(path: &Path, root: &Path) -> CommitConfig {
    match config::load_for(path, root) {
        Ok(config) => CommitConfig::Loaded(Box::new(config)),
        Err(errors) => {
            let text = errors.to_string();
            CommitConfig::Broken(text.replace(&format!("{}/", root.display()), ""))
        }
    }
}

pub(super) enum CommitConfig {
    Loaded(Box<CigenConfig>),
    Missing,
    /// A config this version of cigen can't load, such as one written for an older version
    Broken(String),
}

/// The commit's own config. Errors name files relative to the repository, not the worktree.
pub(super) fn own(root: &Path) -> Result<CommitConfig> {
    let relative = |text: String| text.replace(&format!("{}/", root.display()), "");
    let path = match config::find(root) {
        Ok(path) => path,
        // Both layouts at once is a broken config, not a missing one.
        Err(error) if root.join("cigen.yml").is_file() && root.join(".cigen").is_dir() => {
            return Ok(CommitConfig::Broken(relative(error.to_string())));
        }
        Err(_) => return Ok(CommitConfig::Missing),
    };
    Ok(match config::load(&path) {
        Ok(config) => CommitConfig::Loaded(Box::new(config)),
        Err(errors) => CommitConfig::Broken(relative(errors.to_string())),
    })
}

fn config_error(origin: &Path, errors: ConfigErrors) -> anyhow::Error {
    anyhow::anyhow!("the config at {} doesn't load:\n{errors}", origin.display())
}
