//! The rust module's cache of cargo's downloads and `target/`.
//!
//! On GitHub, `Swatinem/rust-cache` restores on every ref and saves only where its `save-if`
//! is true: on `save_branch` (`main` unless set), under a trigger that runs its own ref's code
//! (`modules::save_branch`). A `target/` is large, and pull requests saving theirs would evict
//! the default branch's entries from the repository's 10 GB cache. The key is rust-cache's own,
//! unchanged.
//!
//! On CircleCI, the cache is keyed on the toolchain and the lockfile, restored from the newest
//! save with the same toolchain on a miss, and saved after the job's steps on every branch.
use super::{Rust, Toolchain};
use crate::modules::in_path;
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
                        paths: vec![
                            "~/.cargo/registry".to_string(),
                            "~/.cargo/git".to_string(),
                            in_path(&self.path, "target"),
                        ],
                        extra: BTreeMap::new(),
                    },
                };
                Ok((vec![restore], vec![save]))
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
            extra: BTreeMap::new(),
        })
    }

    fn circleci_cache_key(&self) -> (String, String) {
        let toolchain = match &self.toolchain {
            Toolchain::File(file) => format!("{{{{ checksum \"{file}\" }}}}"),
            Toolchain::Channel(channel) => channel.clone(),
        };
        let prefix = format!("cargo-v1-{{{{ arch }}}}-{toolchain}-");
        let key = format!("{prefix}{{{{ checksum \"{}\" }}}}", self.lockfile);
        (key, prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::save_branch::SaveBranch;

    const EVENTS: &str = "(github.event_name == 'push' || github.event_name == 'pull_request' || github.event_name == 'merge_group' || github.event_name == 'workflow_dispatch' || github.event_name == 'schedule')";

    fn save_if(save_branch: SaveBranch) -> String {
        let rust = Rust {
            path: ".".to_string(),
            toolchain: Toolchain::Channel("stable".to_string()),
            components: Vec::new(),
            targets: Vec::new(),
            cache: true,
            save_branch,
            lockfile: "Cargo.lock".to_string(),
            overrides: None,
        };
        let Step::Uses(step) = rust.github_cache_step() else {
            panic!("expected rust-cache");
        };
        step.with["save-if"].as_str().unwrap().to_string()
    }

    #[test]
    fn only_save_branch_saves_on_github() {
        assert_eq!(
            save_if(SaveBranch::Branch("main".to_string())),
            format!("${{{{ github.ref == 'refs/heads/main' && {EVENTS} }}}}")
        );
        assert_eq!(
            save_if(SaveBranch::Branch("release/1".to_string())),
            format!("${{{{ github.ref == 'refs/heads/release/1' && {EVENTS} }}}}")
        );
    }

    #[test]
    fn every_branch_saves_under_a_trusted_trigger() {
        assert_eq!(save_if(SaveBranch::Every), format!("${{{{ {EVENTS} }}}}"));
    }
}
