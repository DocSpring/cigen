//! The `remote` parameter: an S3-compatible bucket, the secrets holding its keys, and the checks
//! every value passes before it reaches a shell command, a TOML string or a GitHub expression.
use crate::modules::shell::check_token;
use anyhow::{Result, bail};
use serde::Deserialize;

/// An S3-compatible remote. None of it is secret: the keys come from the CI provider's secrets.
/// On GitHub, `bucket`, `region`, `endpoint` and `prefix` may each be a repository variable or
/// secret (`${{ vars.NAME }}`), passed to kache-action as written.
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Remote {
    pub(super) bucket: String,
    #[serde(default = "region")]
    pub(super) region: String,
    #[serde(default)]
    pub(super) endpoint: Option<String>,
    #[serde(default = "prefix")]
    pub(super) prefix: String,
    /// GitHub: the secrets holding the keys, read-only in the repository's secrets and
    /// read-write in `write_environment`'s, unless the write keys have names of their own.
    #[serde(default = "access_key_secret")]
    pub(super) access_key_secret: String,
    #[serde(default = "secret_key_secret")]
    pub(super) secret_key_secret: String,
    /// GitHub: the write keys' secrets when they aren't named as the read keys'. They live only
    /// in `write_environment`, so a run that doesn't name it gets the read keys instead.
    #[serde(default)]
    pub(super) write_access_key_secret: Option<String>,
    #[serde(default)]
    pub(super) write_secret_key_secret: Option<String>,
}

/// The secrets holding the remote's keys unless the config names others, named as kache names
/// its variables.
pub(super) const ACCESS_KEY: &str = "KACHE_S3_ACCESS_KEY";
pub(super) const SECRET_KEY: &str = "KACHE_S3_SECRET_KEY";

fn access_key_secret() -> String {
    ACCESS_KEY.to_string()
}

fn secret_key_secret() -> String {
    SECRET_KEY.to_string()
}

fn region() -> String {
    "us-east-1".to_string()
}

fn prefix() -> String {
    "artifacts".to_string()
}

impl Remote {
    /// The values only GitHub can use: an expression, or secrets under other names.
    pub(super) fn github_only(&self) -> Option<&'static str> {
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
        } else if self.write_access_key_secret.is_some() || self.write_secret_key_secret.is_some() {
            Some("`remote.write_access_key_secret` or `remote.write_secret_key_secret`")
        } else {
            None
        }
    }

    /// The GitHub expression for a key: the write key's secret when it has a name of its own,
    /// else the read key's. Only a job that names `write_environment` has the write secret, so
    /// everywhere else it's empty and `||` gives the read key.
    pub(super) fn github_key(read: &str, write: Option<&str>) -> String {
        match write {
            Some(write) => format!("${{{{ secrets.{write} || secrets.{read} }}}}"),
            None => format!("${{{{ secrets.{read} }}}}"),
        }
    }
}

/// `vars.NAME` or `secrets.NAME` when `value` is exactly `${{ vars.NAME }}` or
/// `${{ secrets.NAME }}`, the only expressions a remote value may be: anything more could read
/// other data, and the value goes into the action's inputs as written.
pub(super) fn expression(value: &str) -> Option<&str> {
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

/// Each value goes into a shell command, a TOML string and a GitHub expression, so only plain
/// characters pass, and an endpoint must be `https://` with no user info: credentials never go in
/// a URL, and kache itself refuses plain HTTP to anything but loopback.
/// A value that is a `${{ vars.NAME }}` or `${{ secrets.NAME }}` expression passes as it is: the
/// variable's value never reaches a shell command, only kache-action's inputs, and a
/// variable's endpoint can't be checked, but kache refuses plain HTTP itself.
pub(super) fn check_remote(remote: &Remote) -> Result<()> {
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
    let secrets = [
        ("remote.access_key_secret", Some(&remote.access_key_secret)),
        ("remote.secret_key_secret", Some(&remote.secret_key_secret)),
        (
            "remote.write_access_key_secret",
            remote.write_access_key_secret.as_ref(),
        ),
        (
            "remote.write_secret_key_secret",
            remote.write_secret_key_secret.as_ref(),
        ),
    ];
    for (what, name) in secrets {
        if let Some(name) = name.filter(|name| !secret_name(name)) {
            bail!(
                "`{what}: {name}` isn't a secret's name: letters, digits and `_`, not starting with a digit or `GITHUB_`"
            );
        }
    }
    check_write_keys(remote)?;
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

/// The write keys' names come as a pair, each different from its read key's: one alone would
/// mix a read key with a write key, and a name equal to the read key's changes nothing.
fn check_write_keys(remote: &Remote) -> Result<()> {
    match (
        &remote.write_access_key_secret,
        &remote.write_secret_key_secret,
    ) {
        (None, None) => Ok(()),
        (Some(_), None) | (None, Some(_)) => bail!(
            "`remote.write_access_key_secret` and `remote.write_secret_key_secret` name the write keys together; set both or neither"
        ),
        (Some(access), Some(secret)) => {
            for (what, write, read) in [
                ("access_key_secret", access, &remote.access_key_secret),
                ("secret_key_secret", secret, &remote.secret_key_secret),
            ] {
                if write == read {
                    bail!(
                        "`remote.write_{what}: {write}` is `remote.{what}` too; for one name, remove `write_{what}` and store the write key under that name in `write_environment`'s secrets"
                    );
                }
            }
            Ok(())
        }
    }
}
