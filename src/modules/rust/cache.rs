//! The rust module's cache of cargo's downloads and `target/`.
//!
//! On GitHub, `Swatinem/rust-cache` restores on every ref and saves only where its `save-if`
//! is true: on `save_branch` (the repository's default branch unless set), under a trigger that
//! runs its own ref's code (`modules::save_branch`). A `target/` is large, and pull requests
//! saving theirs would evict the default branch's entries from the repository's 10 GB cache. The
//! key is rust-cache's own, unchanged.
//!
//! On CircleCI, the cache is keyed on the toolchain and the lockfile, restored from the newest
//! save with the same toolchain on a miss, pruned and saved after the job's steps on every branch
//! (`circleci_prune`).
use super::{Rust, Toolchain};
use crate::schema::{RestoreCacheDefinition, SaveCacheDefinition, Step, UsesStep};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// `Swatinem/rust-cache` v2.9.3.
const RUST_CACHE: &str = crate::actions::RUST_CACHE;

impl Rust {
    /// The steps before the job's own and after them.
    pub(super) fn cache_steps(&self, provider: &str) -> Result<(Vec<Step>, Vec<Step>)> {
        match provider {
            "github" => Ok((vec![self.github_cache_step()], Vec::new())),
            "circleci" => {
                if self.save_branch.circleci_branch().is_none() {
                    bail!(
                        "`save_branch: \"*\"` is for GitHub Actions: on CircleCI every branch already saves the cargo cache, under a key the lockfile names, and the rust module doesn't use `save_branch` there; remove it, or set it to a branch, such as `main`"
                    );
                }
                let (key, prefix) = self.circleci_cache_key();
                let restore = Step::RestoreCache {
                    restore_cache: RestoreCacheDefinition {
                        name: Some("Restore cargo cache".to_string()),
                        key: None,
                        keys: vec![key.clone(), prefix],
                        restore_keys: Vec::new(),
                        extra: BTreeMap::new(),
                    },
                };
                let save = Step::SaveCache {
                    save_cache: SaveCacheDefinition {
                        name: Some("Save cargo cache".to_string()),
                        key: Some(key),
                        paths: super::circleci_prune::paths(&self.path),
                        extra: BTreeMap::new(),
                    },
                };
                Ok((
                    vec![restore, super::circleci_prune::incremental_step()],
                    vec![super::circleci_prune::prune_step(&self.path), save],
                ))
            }
            other => bail!("the rust module doesn't support provider `{other}`"),
        }
    }

    pub(super) fn github_cache_step(&self) -> Step {
        let mut with = BTreeMap::new();
        if self.path != "." {
            with.insert(
                "workspaces".to_string(),
                format!("{} -> target", self.path).into(),
            );
        }
        with.insert(
            "save-if".to_string(),
            format!("${{{{ {} }}}}", self.save_branch.github_condition()).into(),
        );
        Step::Uses(UsesStep {
            name: Some("Cache cargo".to_string()),
            uses: RUST_CACHE.to_string(),
            with,
            condition: None,
            trust_inputs: None,
            extra: BTreeMap::new(),
        })
    }

    fn circleci_cache_key(&self) -> (String, String) {
        let toolchain = match &self.toolchain {
            Toolchain::File(file) => format!("{{{{ checksum \"{file}\" }}}}"),
            Toolchain::Channel(channel) => channel.clone(),
            Toolchain::Msrv(msrv) => msrv.version.clone(),
        };
        // v2: the pruned cache. A key is written once, so v1's would never be replaced.
        let prefix = format!("cargo-v2-{{{{ arch }}}}-{toolchain}-");
        let key = format!("{prefix}{{{{ checksum \"{}\" }}}}", self.lockfile);
        (key, prefix)
    }
}
