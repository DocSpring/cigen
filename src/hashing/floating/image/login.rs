//! The login a digest lookup sends a private registry (#952). It's the login the job pulls the
//! image with, read from the environment `cigen hash` runs in, or else Docker's own: an entry in
//! `config.json`'s `auths`, or its credential helper. A login's values are never printed or kept.

use super::super::TIMEOUT;
use super::reference::{DOCKER_HUB, DOCKER_HUB_ALIASES};
use crate::hashing::floating::WrittenLogin;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// A login's values, and where they came from (for messages). Its `Debug` leaves the password
/// out.
#[derive(Clone)]
pub(super) struct Login {
    pub username: String,
    pub password: String,
    /// Where it came from: "the image's `credentials`", "Docker's config.json".
    pub from: String,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("username", &self.username)
            .field("from", &self.from)
            .finish_non_exhaustive()
    }
}

/// The login for a lookup on `registry`: the job's own (`written`), or else Docker's. When the
/// job gives one that can't be read here, the second value says why, for the lookup's error.
pub(super) fn find(
    registry: &str,
    written: Option<&WrittenLogin>,
) -> (Option<Login>, Option<String>) {
    let mut unread = None;
    if let Some(written) = written {
        match (read(&written.username), read(&written.password)) {
            (Ok(username), Ok(password)) => {
                return (
                    Some(Login {
                        username,
                        password,
                        from: "the image's `credentials`".to_string(),
                    }),
                    None,
                );
            }
            (Err(why), _) | (_, Err(why)) => unread = Some(why),
        }
    }
    (docker(registry), unread)
}

/// GitHub's contexts that the runner also sets as environment variables, by expression.
const GITHUB_VARIABLES: [(&str, &str); 3] = [
    ("github.actor", "GITHUB_ACTOR"),
    ("github.repository_owner", "GITHUB_REPOSITORY_OWNER"),
    ("github.triggering_actor", "GITHUB_TRIGGERING_ACTOR"),
];

/// A written login value as the hash step sees it: `$NAME`, `${NAME}` and `${{ env.NAME }}`
/// from its environment, anything without a `$` as written.
fn read(written: &str) -> Result<String, String> {
    let text = written.trim();
    if let Some(inner) = text
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
    {
        let inner = inner.trim();
        let name = inner.strip_prefix("env.").map(str::to_string).or_else(|| {
            GITHUB_VARIABLES
                .iter()
                .find(|(expression, _)| *expression == inner)
                .map(|(_, name)| name.to_string())
        });
        return match name {
            Some(name) if is_name(&name) => variable(&name, written),
            _ => Err(format!(
                "`{written}` is a GitHub expression the hash step can't read; give the secret to \
                 the job's `env` and write `${{{{ env.<NAME> }}}}`"
            )),
        };
    }
    let name = text
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| text.strip_prefix('$'));
    match name {
        Some(name) if is_name(name) => variable(name, written),
        _ if text.contains('$') => Err(format!(
            "`{written}` isn't one environment variable cigen can read"
        )),
        _ => Ok(text.to_string()),
    }
}

fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn variable(name: &str, written: &str) -> Result<String, String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("`{written}` isn't set in the environment `cigen hash` runs in"))
}

/// Docker's config directory: `$DOCKER_CONFIG`, else `~/.docker`.
fn docker_dir() -> Option<PathBuf> {
    std::env::var_os("DOCKER_CONFIG")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".docker")))
}

/// The registry a `config.json` key names: `ghcr.io`, `https://ghcr.io`, or Docker Hub's
/// `https://index.docker.io/v1/`.
fn registry_of(key: &str) -> String {
    let host = key
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://");
    let host = host.split('/').next().unwrap_or_default();
    if DOCKER_HUB_ALIASES.contains(&host) {
        DOCKER_HUB.to_string()
    } else {
        host.to_string()
    }
}

/// Docker's login for `registry`, as `docker pull` finds it: the registry's credential helper
/// (`credHelpers`), its entry in `auths`, or the default helper (`credsStore`).
fn docker(registry: &str) -> Option<Login> {
    let path = docker_dir()?.join("config.json");
    let text = std::fs::read_to_string(path).ok()?;
    let config: serde_json::Value = serde_json::from_str(&text).ok()?;
    let entry = |key: &str| {
        config
            .get(key)
            .and_then(serde_json::Value::as_object)?
            .iter()
            .find(|(name, _)| registry_of(name) == registry)
            .map(|(_, value)| value.clone())
    };
    if let Some(helper) = entry("credHelpers") {
        return helper
            .as_str()
            .and_then(|helper| from_helper(helper, registry));
    }
    if let Some(login) = entry("auths").and_then(|entry| from_auths(&entry)) {
        return Some(login);
    }
    config
        .get("credsStore")
        .and_then(serde_json::Value::as_str)
        .and_then(|helper| from_helper(helper, registry))
}

/// An `auths` entry's login: `auth` (base64 of `username:password`), or the two fields.
fn from_auths(entry: &serde_json::Value) -> Option<Login> {
    use base64::Engine;
    let field = |name: &str| {
        entry
            .get(name)
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
    };
    let (username, password) = match field("auth") {
        Some(auth) => {
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(auth.trim())
                .ok()?;
            let decoded = String::from_utf8(decoded).ok()?;
            let (username, password) = decoded.split_once(':')?;
            (username.to_string(), password.to_string())
        }
        None => (
            field("username")?.to_string(),
            field("password")?.to_string(),
        ),
    };
    (!username.is_empty() && !password.is_empty()).then(|| Login {
        username,
        password,
        from: "Docker's config.json".to_string(),
    })
}

/// The login `docker-credential-<helper> get` gives for `registry`, stopped after the lookup's
/// timeout. An identity token (`<token>`) isn't a login a registry's token service takes here.
fn from_helper(helper: &str, registry: &str) -> Option<Login> {
    if helper.is_empty()
        || !helper
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    {
        return None;
    }
    let server = if registry == DOCKER_HUB {
        "https://index.docker.io/v1/".to_string()
    } else {
        registry.to_string()
    };
    let mut child = Command::new(format!("docker-credential-{helper}"))
        .arg("get")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let _ = child
        .stdin
        .take()?
        .write_all(format!("{server}\n").as_bytes());
    let started = std::time::Instant::now();
    while child.try_wait().ok()?.is_none() {
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let field = |name: &str| {
        answer
            .get(name)
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let username = field("Username").filter(|username| username != "<token>")?;
    Some(Login {
        username,
        password: field("Secret")?,
        from: format!("Docker's `{helper}` credential helper"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_value_without_a_dollar_is_itself() {
        assert_eq!(read("example-bot").unwrap(), "example-bot");
    }

    #[test]
    fn a_github_expression_other_than_env_says_how_to_make_it_readable() {
        let error = read("${{ secrets.TOKEN }}").unwrap_err();
        assert!(error.contains("${{ env.<NAME> }}"), "{error}");
    }

    #[test]
    fn a_value_made_of_more_than_one_variable_is_refused() {
        assert!(read("$USER-$HOST").is_err());
    }

    #[test]
    fn config_keys_name_their_registry() {
        assert_eq!(registry_of("https://index.docker.io/v1/"), DOCKER_HUB);
        assert_eq!(registry_of("docker.io"), DOCKER_HUB);
        assert_eq!(registry_of("https://ghcr.io"), "ghcr.io");
        assert_eq!(registry_of("127.0.0.1:5000"), "127.0.0.1:5000");
    }

    #[test]
    fn an_auths_entry_gives_its_login_and_debug_hides_the_password() {
        let entry = serde_json::json!({ "auth": "Ym90OnMzY3JldA==" });
        let login = from_auths(&entry).unwrap();
        assert_eq!(
            (login.username.as_str(), login.password.as_str()),
            ("bot", "s3cret")
        );
        assert!(!format!("{login:?}").contains("s3cret"));
    }

    #[test]
    fn a_helper_name_with_a_path_in_it_is_never_run() {
        assert!(from_helper("../../bin/sh", "ghcr.io").is_none());
    }
}
