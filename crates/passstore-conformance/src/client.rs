//! The store under test, seen only from outside: its base URL, a command that mints tokens for
//! claims, and a command that makes it know a repository. Every answer is checked against the
//! protocol (DIRECTION.md, "The protocol") as it's read.

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::hash::{BuildHasher, RandomState};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// A token's claims, as the token command reads them.
#[derive(Debug, Clone)]
pub struct Claims {
    pub repository_id: u64,
    pub owner_id: u64,
    pub git_ref: String,
    pub event: String,
    pub sha: String,
    pub audience: String,
}

/// A repository the store knows, as the setup command is told it.
#[derive(Debug, Clone, Default)]
pub struct Repository {
    pub default_branch: Option<String>,
    pub public: bool,
    pub trusted_refs: Vec<String>,
}

/// One pass in a lookup's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    pub key: String,
    pub scope: String,
    pub sha: String,
    pub git_ref: String,
}

pub struct Store {
    base: String,
    token_cmd: String,
    setup_cmd: String,
    /// The next fresh repository id: each case's repositories are new, so runs never share state.
    next_id: AtomicU64,
    /// 64 hex characters, new for each run: the hash part of every key.
    hash: String,
}

impl Store {
    pub fn new(base: &str, token_cmd: &str, setup_cmd: &str) -> Self {
        let random = RandomState::new();
        // Below 2^53, so a store that reads ids as JavaScript numbers reads them exactly.
        let start = 1_000_000_000_000 + (random.hash_one(0u8) % (1 << 50));
        let hash = (0u8..4)
            .map(|n| format!("{:016x}", random.hash_one(n + 1)))
            .collect();
        Self {
            base: base.trim_end_matches('/').to_string(),
            token_cmd: token_cmd.to_string(),
            setup_cmd: setup_cmd.to_string(),
            next_id: AtomicU64::new(start),
            hash,
        }
    }

    /// A key for `job`: `cigen/1/0/<job>/<this run's hash>`.
    pub fn key(&self, job: &str) -> String {
        format!("cigen/1/0/{job}/{}", self.hash)
    }

    /// A new repository the store knows as `repository` says, and its id.
    pub fn repository(&self, repository: &Repository) -> Result<u64> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let mut setup = json!({
            "repository_id": id,
            "owner_id": id,
            "default_branch": repository.default_branch,
            "public": repository.public,
        });
        if !repository.trusted_refs.is_empty() {
            setup["trusted_refs"] = json!(repository.trusted_refs);
        }
        run(&self.setup_cmd, &setup).context("CIGEN_CONFORMANCE_SETUP_CMD")?;
        Ok(id)
    }

    /// Tells the store more about repository `id` (`trusted_refs` added later).
    pub fn update(&self, id: u64, repository: &Repository) -> Result<()> {
        let setup = json!({
            "repository_id": id,
            "owner_id": id,
            "default_branch": repository.default_branch,
            "public": repository.public,
            "trusted_refs": repository.trusted_refs,
        });
        run(&self.setup_cmd, &setup).context("CIGEN_CONFORMANCE_SETUP_CMD")?;
        Ok(())
    }

    /// A token for `claims`, from the token command.
    pub fn token(&self, claims: &Claims) -> Result<String> {
        let input = json!({
            "repository_id": claims.repository_id,
            "repository_owner_id": claims.owner_id,
            "ref": claims.git_ref,
            "event_name": claims.event,
            "sha": claims.sha,
            "run_id": 1,
            "run_attempt": 1,
            "aud": claims.audience,
        });
        let token = run(&self.token_cmd, &input).context("CIGEN_CONFORMANCE_TOKEN_CMD")?;
        ensure!(
            !token.is_empty(),
            "CIGEN_CONFORMANCE_TOKEN_CMD printed no token"
        );
        Ok(token)
    }

    /// POSTs `body` to `<base>/<path>` with this `Authorization` value, or none: the status and
    /// the body's text. Follows no redirects.
    pub fn post(
        &self,
        path: &str,
        authorization: Option<&str>,
        body: &str,
    ) -> Result<(u16, String)> {
        let url = format!("{}/{path}", self.base);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        let mut request = agent.post(&url).header("Content-Type", "application/json");
        if let Some(value) = authorization {
            request = request.header("Authorization", value);
        }
        let mut response = request.send(body).with_context(|| format!("POST {url}"))?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().unwrap_or_default();
        Ok((status, text))
    }

    /// A lookup of `keys` with `token` (or none, naming `repository_id`): the status, and the
    /// passes when it's a 200. A 200's answer must follow the protocol.
    pub fn lookup(
        &self,
        token: Option<&str>,
        keys: &[&str],
        repository_id: Option<u64>,
    ) -> Result<(u16, Vec<Pass>)> {
        let mut body = json!({ "keys": keys });
        if let Some(id) = repository_id {
            body["repository_id"] = json!(id);
        }
        let bearer = token.map(|token| format!("Bearer {token}"));
        let (status, text) = self.post("v1/lookup", bearer.as_deref(), &body.to_string())?;
        if status != 200 {
            return Ok((status, Vec::new()));
        }
        Ok((status, passes(&text, keys)?))
    }

    /// A lookup that must succeed: the scopes of the passes, in the answer's order.
    pub fn scopes(&self, token: &str, key: &str) -> Result<Vec<String>> {
        let (status, passes) = self.lookup(Some(token), &[key], None)?;
        ensure!(status == 200, "a lookup answered {status}, not 200");
        Ok(passes.into_iter().map(|pass| pass.scope).collect())
    }

    /// Records `key` with a body that lies about its ref and commit, as a run could: the status.
    /// A 2xx's answer must follow the protocol, and say it was recorded.
    pub fn record(&self, token: &str, key: &str) -> Result<u16> {
        let job = key.split('/').nth(3).unwrap_or("job");
        let body = json!({
            "key": key, "job": job, "sha": "forged", "ref": "refs/heads/main",
            "run_url": "https://example.com/run/1", "run_attempt": 1, "cigen_version": "conformance",
        });
        let bearer = format!("Bearer {token}");
        let (status, text) = self.post("v1/record", Some(&bearer), &body.to_string())?;
        if (200..300).contains(&status) {
            recorded(&text)?;
        }
        Ok(status)
    }
}

/// The passes of a lookup's answer, checked: an object whose `passed` lists objects with string
/// `key`, `scope` (`trusted` or `ref`), `sha` and `ref`, and optional `run_url`, `recorded_at`
/// and `cigen_version`, each a string or a number; each key at most once, and only keys that
/// were asked.
fn passes(text: &str, asked: &[&str]) -> Result<Vec<Pass>> {
    let value: Value = serde_json::from_str(text)
        .with_context(|| format!("a lookup's 200 isn't JSON: {text:.200}"))?;
    let Some(passed) = value["passed"].as_array() else {
        bail!("a lookup's answer has no `passed` list: {text:.200}");
    };
    let mut seen = BTreeSet::new();
    let mut passes = Vec::new();
    for pass in passed {
        let field = |name: &str| {
            pass[name]
                .as_str()
                .map(String::from)
                .with_context(|| format!("a pass's `{name}` must be a string: {pass}"))
        };
        let key = field("key")?;
        ensure!(
            asked.contains(&key.as_str()),
            "the answer has a key nobody asked about: {key}"
        );
        ensure!(seen.insert(key.clone()), "the answer lists {key} twice");
        let scope = field("scope")?;
        ensure!(
            scope == "trusted" || scope == "ref",
            "a pass's scope is {scope:?}"
        );
        // cigen reads a number as its text (the reference store's `recorded_at` is a counter).
        for optional in ["run_url", "recorded_at", "cigen_version"] {
            let value = &pass[optional];
            let fine = value.is_null() || value.is_string() || value.is_number();
            ensure!(
                fine,
                "a pass's `{optional}` is {value}, not a string or a number"
            );
        }
        passes.push(Pass {
            key,
            scope,
            sha: field("sha")?,
            git_ref: field("ref")?,
        });
    }
    Ok(passes)
}

/// Checks a record's 2xx answer: no body, an object without `recorded`, or `recorded: true`.
/// `recorded: false` (a store over quota) is a conforming answer, but the cases need the pass.
fn recorded(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Ok(());
    }
    let value: Value = serde_json::from_str(text)
        .with_context(|| format!("a record's answer isn't JSON: {text:.200}"))?;
    ensure!(
        value.is_object(),
        "a record's answer isn't an object: {text:.200}"
    );
    match &value["recorded"] {
        Value::Null | Value::Bool(true) => Ok(()),
        Value::Bool(false) => {
            bail!("the store didn't keep a record (`recorded: false`): over quota?")
        }
        other => bail!("a record's `recorded` is {other}, not a boolean"),
    }
}

/// Runs `command` through `sh -c` with `input` on stdin: its trimmed output.
fn run(command: &str, input: &Value) -> Result<String> {
    ensure!(!command.trim().is_empty(), "the command isn't set");
    let mut child = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .with_context(|| format!("running `{command}`"))?;
    let mut stdin = child.stdin.take().context("the command's stdin")?;
    stdin.write_all(input.to_string().as_bytes())?;
    drop(stdin);
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "`{command}` failed ({})",
        output.status
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_breaks_the_protocol_is_caught() {
        let good = r#"{"passed":[{"key":"a","scope":"trusted","sha":"s","ref":"r"}]}"#;
        assert_eq!(passes(good, &["a"]).unwrap().len(), 1);
        for bad in [
            "not json",
            "{}",
            r#"{"passed":[{"key":"b","scope":"trusted","sha":"s","ref":"r"}]}"#,
            r#"{"passed":[{"key":"a","scope":"main","sha":"s","ref":"r"}]}"#,
            r#"{"passed":[{"key":"a","scope":"ref","ref":"r"}]}"#,
            r#"{"passed":[{"key":"a","scope":"ref","sha":"s","ref":"r","run_url":true}]}"#,
            r#"{"passed":[{"key":"a","scope":"ref","sha":"s","ref":"r"},
                          {"key":"a","scope":"trusted","sha":"s","ref":"r"}]}"#,
        ] {
            assert!(passes(bad, &["a"]).is_err(), "{bad}");
        }
        for fine in ["", "{}", r#"{"recorded":true}"#] {
            assert!(recorded(fine).is_ok(), "{fine}");
        }
        for bad in ["[]", "x", r#"{"recorded":"yes"}"#, r#"{"recorded":false}"#] {
            assert!(recorded(bad).is_err(), "{bad}");
        }
    }
}
