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
            meaning: "an S3-compatible bucket kache shares compiles through: `bucket`, and optionally `region` (`us-east-1`), `endpoint` (`https://` only) and `prefix` (`artifacts`); on GitHub each may be `${{ vars.NAME }}` or `${{ secrets.NAME }}`, and `access_key_secret` and `secret_key_secret` name the secrets holding the keys (`KACHE_S3_ACCESS_KEY`, `KACHE_S3_SECRET_KEY`)",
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
    #[serde(default = "main")]
    save_branch: String,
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

/// An S3-compatible remote. None of it is secret: the keys come from the CI provider's secrets.
/// On GitHub, `bucket`, `region`, `endpoint` and `prefix` may each be a repository variable or
/// secret (`${{ vars.NAME }}`), passed to kache-action as written.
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
    /// GitHub: the secrets holding the keys, read-only in the repository's secrets and
    /// read-write in `write_environment`'s.
    #[serde(default = "access_key_secret")]
    access_key_secret: String,
    #[serde(default = "secret_key_secret")]
    secret_key_secret: String,
}

/// The secrets holding the remote's keys unless the config names others, named as kache names
/// its variables.
const ACCESS_KEY: &str = "KACHE_S3_ACCESS_KEY";
const SECRET_KEY: &str = "KACHE_S3_SECRET_KEY";

fn access_key_secret() -> String {
    ACCESS_KEY.to_string()
}

fn secret_key_secret() -> String {
    SECRET_KEY.to_string()
}

impl Remote {
    /// The values only GitHub can use: an expression, or secrets under other names.
    fn github_only(&self) -> Option<&'static str> {
        let values = [
            Some(&self.bucket),
            Some(&self.region),
            self.endpoint.as_ref(),
            Some(&self.prefix),
        ];
        if values
            .into_iter()
            .flatten()
            .any(|value| expression(value).is_some())
        {
            Some("a `${{ vars.NAME }}` or `${{ secrets.NAME }}` value in `remote`")
        } else if self.access_key_secret != ACCESS_KEY || self.secret_key_secret != SECRET_KEY {
            Some("`remote.access_key_secret` or `remote.secret_key_secret`")
        } else {
            None
        }
    }
}

/// `vars.NAME` or `secrets.NAME` when `value` is exactly `${{ vars.NAME }}` or
/// `${{ secrets.NAME }}`, the only expressions a remote value may be: anything more could read
/// other data, and the value goes into the action's inputs as written.
fn expression(value: &str) -> Option<&str> {
    let inner = value.strip_prefix("${{")?.strip_suffix("}}")?.trim();
    let (context, name) = inner.split_once('.')?;
    (matches!(context, "vars" | "secrets") && secret_name(name)).then_some(inner)
}

/// A name GitHub takes for a variable or secret: letters, digits and `_`, not starting with a
/// digit or `GITHUB_`.
fn secret_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.to_ascii_uppercase().starts_with("GITHUB_")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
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
        save_branch: params.save_branch,
        job: context.job.to_string(),
        remote: params.remote,
        write_environment,
        manifest_key: params.manifest_key,
    }))
}

/// Each value goes into a shell command, a TOML string and a GitHub expression, so only plain
/// characters pass, and an endpoint must be `https://` with no user info: credentials never go in
/// a URL, and kache itself refuses plain HTTP to anything but loopback.
/// A value that is a `${{ vars.NAME }}` or `${{ secrets.NAME }}` expression passes as it is: the
/// variable's value never reaches a shell command, only kache-action's inputs, and a
/// variable's endpoint can't be checked, but kache refuses plain HTTP itself.
fn check_remote(remote: &Remote) -> Result<()> {
    let token = |what: &str, value: &str, extra: &str| match expression(value) {
        Some(_) => Ok(()),
        None if value.contains("${{") => bail!(
            "`{what}: {value}` can be a plain value or exactly `${{{{ vars.NAME }}}}` or `${{{{ secrets.NAME }}}}`, nothing more"
        ),
        None => check_token(what, value, extra),
    };
    token("remote.bucket", &remote.bucket, "")?;
    token("remote.region", &remote.region, "")?;
    token("remote.prefix", &remote.prefix, "/")?;
    for (what, name) in [
        ("remote.access_key_secret", &remote.access_key_secret),
        ("remote.secret_key_secret", &remote.secret_key_secret),
    ] {
        if !secret_name(name) {
            bail!(
                "`{what}: {name}` isn't a secret's name: letters, digits and `_`, not starting with a digit or `GITHUB_`"
            );
        }
    }
    if let Some(endpoint) = remote.endpoint.as_deref() {
        if endpoint.contains("${{") {
            // A variable's endpoint, or an error for any other expression.
            return token("remote.endpoint", endpoint, "");
        }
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
            // Only when renamed, so a job with the default secrets hashes as before.
            if remote.access_key_secret != ACCESS_KEY || remote.secret_key_secret != SECRET_KEY {
                resolved["remote"]["access_key_secret"] =
                    serde_json::json!(remote.access_key_secret);
                resolved["remote"]["secret_key_secret"] =
                    serde_json::json!(remote.secret_key_secret);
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
