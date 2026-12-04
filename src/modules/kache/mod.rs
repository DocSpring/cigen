//! The `kache` module: the kache build cache (https://github.com/kunobi-ninja/kache) for a job's
//! Rust compiles, listed after the `rust` module whose toolchain it wraps.
//!
//! A cache must never decide a skip, and a miss or a broken cache must only cost time:
//! `cigen hash` never reads the store, a setup that fails leaves Cargo without a wrapper, and
//! only `save_branch` saves the store, so another branch can't put an artifact in front of its
//! builds. The pinned kache version is in the job's hash, so an upgrade reruns the job.
mod expand;
#[cfg(test)]
mod tests;

use super::shell::check_token;
use super::{Context, Expansion, Module, ModuleSpec, Parameter, parse_params};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;

/// The kache release the module installs unless `version` names another: v2.5.0, 3 Dec 2026.
const VERSION: &str = "2.5.0";

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "kache",
    summary: "Caches the job's Rust compiles with kache, saved only on one branch, so a cold or broken cache only costs time.",
    family: "",
    providers: &["circleci", "github"],
    requires: &["rust"],
    parameters: &[
        Parameter {
            name: "version",
            default: "the release the module pins (`2.5.0`)",
            meaning: "a kache release, such as `2.5.0`",
        },
        Parameter {
            name: "save_branch",
            default: "`main`",
            meaning: "the only branch that saves the kache store; other branches read it",
        },
    ],
    readme: include_str!("README.md"),
    skill: include_str!("SKILL.md"),
    load,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    version: Option<String>,
    #[serde(default = "main")]
    save_branch: String,
}

fn main() -> String {
    "main".to_string()
}

struct Kache {
    version: String,
    save_branch: String,
    /// The job's generated name, in the store's cache key: each job compiles its own crates,
    /// and a cache key is written once, so jobs sharing one would keep only the first store.
    job: String,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    let params: Params = parse_params(params)?;
    let version = params.version.unwrap_or_else(|| VERSION.to_string());
    let release = version.split('.').collect::<Vec<_>>();
    if release.len() != 3
        || release
            .iter()
            .any(|part| part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()))
    {
        bail!(
            "`version: {version}` isn't a kache release; use one such as `{VERSION}` (https://github.com/kunobi-ninja/kache/releases)"
        );
    }
    check_token("save_branch", &params.save_branch, "/")?;
    Ok(Box::new(Kache {
        version,
        save_branch: params.save_branch,
        job: context.job.to_string(),
    }))
}

impl Module for Kache {
    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "version": self.version,
            "save_branch": self.save_branch,
        })
    }

    fn inputs(&self) -> Vec<String> {
        // kache reads the nearest `.kache.toml` above the directory it compiles in.
        vec![".kache.toml".to_string(), "**/.kache.toml".to_string()]
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            "circleci" => Ok(self.circleci()),
            other => bail!("the kache module doesn't support `{other}`"),
        }
    }
}
