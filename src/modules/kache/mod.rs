//! The `kache` module: the kache build cache (https://github.com/kunobi-ninja/kache) for a job's
//! Rust compiles, listed after the `rust` module whose toolchain it wraps.
//!
//! A cache must never decide a skip, and a miss or a broken cache must only cost time:
//! `cigen hash` never reads the store, a setup that fails leaves Cargo without a wrapper, and
//! only `save_branch` saves the store, so another branch can't put an artifact in front of its
//! builds. The pinned kache version is in the job's hash, so an upgrade reruns the job.
mod circleci;
mod expand;
#[cfg(test)]
mod remote_tests;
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
        Parameter {
            name: "remote",
            default: "none: the store is kept in the CI provider's cache",
            meaning: "an S3-compatible bucket kache shares compiles through: `bucket`, and optionally `region` (`us-east-1`), `endpoint` (`https://` only) and `prefix` (`artifacts`)",
        },
        Parameter {
            name: "write_environment",
            default: "`kache-write`, when `remote` is set",
            meaning: "GitHub: the environment holding the remote's write keys, named only on a push to `save_branch`; `null` names none",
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
    #[serde(default)]
    remote: Option<Remote>,
    /// Absent: the default; `null`: no environment.
    #[serde(default, deserialize_with = "present")]
    write_environment: Option<Option<String>>,
}

/// `Some(value)` for a key that's present, `null` included, so `None` means absent.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// An S3-compatible remote. None of it is secret: the keys come from the CI provider's secrets.
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Remote {
    bucket: String,
    #[serde(default = "region")]
    region: String,
    #[serde(default)]
    endpoint: Option<String>,
    #[serde(default = "prefix")]
    prefix: String,
}

fn region() -> String {
    "us-east-1".to_string()
}

fn prefix() -> String {
    "artifacts".to_string()
}

/// The environment `write_environment` names unless it's set.
const WRITE_ENVIRONMENT: &str = "kache-write";

fn main() -> String {
    "main".to_string()
}

struct Kache {
    version: String,
    save_branch: String,
    /// The job's generated name, in the store's cache key: each job compiles its own crates,
    /// and a cache key is written once, so jobs sharing one would keep only the first store.
    job: String,
    remote: Option<Remote>,
    /// GitHub: the environment named on a push to `save_branch`, which holds the write keys.
    write_environment: Option<String>,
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
    // It's compared with `refs/heads/<save_branch>`, so a ref there would never match: the
    // module would never save, and nothing would say so.
    if params.save_branch.starts_with("refs/")
        || params.save_branch.starts_with('/')
        || params.save_branch.ends_with('/')
    {
        bail!(
            "`save_branch: {}` must be a branch name, such as `main` or `release/1`, without `refs/heads/` or a leading or trailing `/`",
            params.save_branch
        );
    }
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
    Ok(Box::new(Kache {
        version,
        save_branch: params.save_branch,
        job: context.job.to_string(),
        remote: params.remote,
        write_environment,
    }))
}

/// Each value goes into a shell command, a TOML string and a GitHub expression, so only plain
/// characters pass, and an endpoint must be `https://` with no user info: credentials never go in
/// a URL, and kache itself refuses plain HTTP to anything but loopback.
fn check_remote(remote: &Remote) -> Result<()> {
    check_token("remote.bucket", &remote.bucket, "")?;
    check_token("remote.region", &remote.region, "")?;
    check_token("remote.prefix", &remote.prefix, "/")?;
    if let Some(endpoint) = &remote.endpoint {
        let Some(host) = endpoint.strip_prefix("https://") else {
            bail!("`remote.endpoint: {endpoint}` must start with `https://`");
        };
        if host.is_empty() || host.contains('@') {
            bail!("`remote.endpoint: {endpoint}` must name a host, with no user or password in it");
        }
        check_token("remote.endpoint", host, "/:")?;
    }
    Ok(())
}

impl Module for Kache {
    fn resolved(&self) -> serde_json::Value {
        let mut resolved = serde_json::json!({
            "version": self.version,
            "save_branch": self.save_branch,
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
            "circleci" => Ok(self.circleci()),
            other => bail!("the kache module doesn't support `{other}`"),
        }
    }
}
