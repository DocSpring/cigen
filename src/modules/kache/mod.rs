//! The `kache` module: the kache build cache (https://github.com/kunobi-ninja/kache) for a job's
//! Rust compiles, listed after the `rust` module whose toolchain it wraps.
//!
//! A cache must never decide a skip, and a miss or a broken cache must only cost time:
//! `cigen hash` never reads the store, a setup that fails leaves Cargo without a wrapper, and
//! only `save_branch` saves the store, so another branch can't put an artifact in front of its
//! builds. The pinned kache version is in the job's hash, so an upgrade reruns the job.
mod circleci;
mod expand;
mod remote;
#[cfg(test)]
mod remote_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod write_keys_tests;

use super::save_branch::SaveBranch;
use super::shell::check_token;
use super::{Context, Expansion, Module, ModuleSpec, Parameter, parse_params};
use anyhow::{Result, bail};
use remote::{ACCESS_KEY, Remote, SECRET_KEY, check_remote};
use serde::Deserialize;
use serde_yaml::Mapping;

/// The kache release the module installs unless `version` names another: v2.5.0, 3 Dec 2026.
const VERSION: &str = "2.5.0";

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "kache",
    summary: "Caches the job's Rust compiles with kache, saved only on one branch, so a cold or broken cache only costs time.",
    family: "",
    providers: &["circleci", "github"],
    reads_hashed: false,
    requires: &["rust"],
    parameters: &[
        Parameter {
            name: "version",
            default: "the release the module pins (`2.5.0`)",
            meaning: "a kache release, such as `2.5.0`",
        },
        Parameter {
            name: "save_branch",
            default: "the repository's default branch: on CircleCI, `default_branch`",
            meaning: "the only branch that saves the kache store; other branches read it",
        },
        Parameter {
            name: "remote",
            default: "none: the store is kept in the CI provider's cache",
            meaning: "an S3-compatible bucket kache shares compiles through: `bucket`, and optionally `region` (`us-east-1`), `endpoint` (`https://` only) and `prefix` (`artifacts`); on GitHub each may be `${{ vars.NAME }}` or `${{ secrets.NAME }}`, and `access_key_secret` and `secret_key_secret` name the secrets holding the keys (`KACHE_S3_ACCESS_KEY`, `KACHE_S3_SECRET_KEY`), and `write_access_key_secret` and `write_secret_key_secret`, together, the write keys' secrets in `write_environment` when they have names of their own",
        },
        Parameter {
            name: "write_environment",
            default: "`kache-write`, when `remote` is set",
            meaning: "GitHub: the environment holding the remote's write keys, named only on a push to `save_branch`; `null` names none",
        },
        Parameter {
            name: "manifest_key",
            default: "none: kache-action's own",
            meaning: "GitHub, with `remote`: kache-action's `manifest-key`, the name of the manifest of what the job compiled, which the next run prefetches; it also turns on kache-action's sharded prefetch and upload",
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
    #[serde(default)]
    save_branch: Option<String>,
    #[serde(default)]
    remote: Option<Remote>,
    /// Absent: the default; `null`: no environment.
    #[serde(default, deserialize_with = "present")]
    write_environment: Option<Option<String>>,
    #[serde(default)]
    manifest_key: Option<String>,
}

/// `Some(value)` for a key that's present, `null` included, so `None` means absent.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// The environment `write_environment` names unless it's set.
const WRITE_ENVIRONMENT: &str = "kache-write";

struct Kache {
    version: String,
    /// Never `"*"`.
    save_branch: SaveBranch,
    /// The job's generated name, in the store's cache key: each job compiles its own crates,
    /// and a cache key is written once, so jobs sharing one would keep only the first store.
    job: String,
    remote: Option<Remote>,
    /// GitHub: the environment named on a push to `save_branch`, which holds the write keys.
    write_environment: Option<String>,
    /// GitHub: kache-action's `manifest-key`.
    manifest_key: Option<String>,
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
    // Every branch saving would let any branch put an artifact in front of `save_branch`'s builds.
    let save_branch = SaveBranch::parse(
        params.save_branch.as_deref(),
        Some(
            "kache's store must come from one branch, so another can't put an artifact in front of its builds",
        ),
        context.default_branch,
    )?;
    if let Some(remote) = &params.remote {
        check_remote(remote)?;
    }
    let write_environment = match (&params.remote, params.write_environment) {
        (None, Some(_)) => bail!(
            "`write_environment` names where the remote's write keys are, so it needs `remote`; set `remote` or remove it"
        ),
        (None, None) => None,
        (Some(_), None) => Some(WRITE_ENVIRONMENT.to_string()),
        (Some(_), Some(name)) => name,
    };
    if let Some(name) = &write_environment {
        check_token("write_environment", name, "")?;
    }
    // With no environment, write keys under other names would have to be repository secrets,
    // which every ref reads.
    if write_environment.is_none()
        && params
            .remote
            .as_ref()
            .is_some_and(|remote| remote.write_access_key_secret.is_some())
    {
        bail!(
            "`remote.write_access_key_secret` and `remote.write_secret_key_secret` name secrets in `write_environment`, so they need one; remove them, or set `write_environment` instead of `null`"
        );
    }
    if let Some(key) = &params.manifest_key {
        // kache-action reads `manifest-key` only with S3.
        if params.remote.is_none() {
            bail!(
                "`manifest_key` names the manifest kache keeps in the remote, so it needs `remote`; set `remote` or remove it"
            );
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || "._+-".contains(c);
        if key.is_empty() || !key.chars().all(plain) {
            bail!(
                "`manifest_key: {key}` can only contain letters, digits and `._+-`, because it goes into kache-action's inputs and the remote's object names"
            );
        }
    }
    Ok(Box::new(Kache {
        version,
        save_branch,
        job: context.job.to_string(),
        remote: params.remote,
        write_environment,
        manifest_key: params.manifest_key,
    }))
}

impl Module for Kache {
    fn resolved(&self) -> serde_json::Value {
        let mut resolved = serde_json::json!({
            "version": self.version,
            "save_branch": self.save_branch.resolved(),
        });
        // Only when set, so a job without a remote hashes as before.
        if let Some(remote) = &self.remote {
            resolved["remote"] = serde_json::json!({
                "bucket": remote.bucket,
                "region": remote.region,
                "endpoint": remote.endpoint,
                "prefix": remote.prefix,
            });
            resolved["write_environment"] = serde_json::json!(self.write_environment);
            // Only when renamed, so a job with the default secrets hashes as before.
            if remote.access_key_secret != ACCESS_KEY || remote.secret_key_secret != SECRET_KEY {
                resolved["remote"]["access_key_secret"] =
                    serde_json::json!(remote.access_key_secret);
                resolved["remote"]["secret_key_secret"] =
                    serde_json::json!(remote.secret_key_secret);
            }
            if remote.write_access_key_secret.is_some() {
                resolved["remote"]["write_access_key_secret"] =
                    serde_json::json!(remote.write_access_key_secret);
                resolved["remote"]["write_secret_key_secret"] =
                    serde_json::json!(remote.write_secret_key_secret);
            }
        }
        if let Some(key) = &self.manifest_key {
            resolved["manifest_key"] = serde_json::json!(key);
        }
        resolved
    }

    fn inputs(&self) -> Vec<String> {
        // kache reads the nearest `.kache.toml` above the directory it compiles in.
        vec![".kache.toml".to_string(), "**/.kache.toml".to_string()]
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => Ok(self.github()),
            "circleci" => {
                if self.manifest_key.is_some() {
                    bail!(
                        "`manifest_key` sets kache-action's `manifest-key`, which is for GitHub Actions only; remove it for CircleCI"
                    );
                }
                if let Some(what) = self.remote.as_ref().and_then(Remote::github_only) {
                    bail!(
                        "{what} is for GitHub Actions only; on CircleCI, write the remote's values out, and give the keys as `KACHE_S3_ACCESS_KEY` and `KACHE_S3_SECRET_KEY` in the job's environment"
                    );
                }
                Ok(self.circleci())
            }
            other => bail!("the kache module doesn't support `{other}`"),
        }
    }
}
