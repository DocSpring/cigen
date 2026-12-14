//! The store under test, seen only from outside: its base URL, a command that mints tokens for
//! claims, and a command that makes it know a repository. Every answer is checked against the
//! protocol (DIRECTION.md, "The protocol") as it's read.

use crate::answers::{passes, recorded};
use crate::command::run;
use crate::url::may_carry_token;
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::hash::{BuildHasher, RandomState};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The longest cigen's client waits for one call (`CALL_TIMEOUT` in src/store/http.rs): a store that answers slower
/// is no use to it, since every lookup then fails open and runs its jobs.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(2);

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

/// A commit sha for `text`, shaped like a GitHub Actions ID token's `sha` claim (40 lowercase hex
/// characters), since a store may refuse any other: the same text always gives the same sha.
pub fn commit_sha(text: &str) -> String {
    // FNV-1a, run with five seeds: a stable, dependency-free spread of the text over 40 hex digits.
    (0..5u64)
        .map(|seed| {
            let hash = text.bytes().fold(
                0xcbf2_9ce4_8422_2325_u64 ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15),
                |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3),
            );
            format!("{:08x}", hash >> 32)
        })
        .collect()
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
    /// Every token minted this run, taken out of any text the harness prints (`redact`).
    minted: Mutex<Vec<String>>,
}

impl Store {
    /// The store at `base`, which must be able to carry a token as cigen's client sends one: HTTPS, or plain HTTP to
    /// this machine, with no user info.
    pub fn new(base: &str, token_cmd: &str, setup_cmd: &str) -> Result<Self> {
        ensure!(
            may_carry_token(base),
            "CIGEN_CONFORMANCE_URL `{base}` can't carry a token: it must be HTTPS, or plain HTTP to localhost, \
             127.0.0.1 or [::1], with no user info"
        );
        let random = RandomState::new();
        // Below 2^53, so a store that reads ids as JavaScript numbers reads them exactly.
        let start = 1_000_000_000_000 + (random.hash_one(0u8) % (1 << 50));
        let hash = (0u8..4)
            .map(|n| format!("{:016x}", random.hash_one(n + 1)))
            .collect();
        Ok(Self {
            base: base.trim_end_matches('/').to_string(),
            token_cmd: token_cmd.to_string(),
            setup_cmd: setup_cmd.to_string(),
            next_id: AtomicU64::new(start),
            hash,
            minted: Mutex::new(Vec::new()),
        })
    }

    /// `text` with every token minted this run replaced by `<token>`: a store's answer can quote one back.
    pub fn redact(&self, text: &str) -> String {
        let minted = self
            .minted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        minted
            .iter()
            .filter(|token| !token.is_empty())
            .fold(text.to_string(), |text, token| {
                text.replace(token.as_str(), "<token>")
            })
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
        run("CIGEN_CONFORMANCE_SETUP_CMD", &self.setup_cmd, &setup)?;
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
        run("CIGEN_CONFORMANCE_SETUP_CMD", &self.setup_cmd, &setup)?;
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
        let token = run("CIGEN_CONFORMANCE_TOKEN_CMD", &self.token_cmd, &input)?;
        self.minted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(token.clone());
        ensure!(
            !token.is_empty(),
            "CIGEN_CONFORMANCE_TOKEN_CMD printed no token"
        );
        Ok(token)
    }

    /// POSTs `body` to `<base>/<path>` with this `Authorization` value, or none: the status and
    /// the body's text. Follows no redirects, and plain HTTP (to this machine) skips any proxy, as
    /// cigen's client does. An answer slower than `CALL_TIMEOUT` fails.
    pub fn post(
        &self,
        path: &str,
        authorization: Option<&str>,
        body: &str,
    ) -> Result<(u16, String)> {
        let url = format!("{}/{path}", self.base);
        let mut config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .max_redirects(0)
            .http_status_as_error(false);
        if url.starts_with("http://") {
            config = config.proxy(None);
        }
        let agent: ureq::Agent = config.build().into();
        let mut request = agent.post(&url).header("Content-Type", "application/json");
        if let Some(value) = authorization {
            request = request.header("Authorization", value);
        }
        let started = Instant::now();
        let mut response = request.send(body).with_context(|| format!("POST {url}"))?;
        let status = response.status().as_u16();
        let text = response.body_mut().read_to_string().unwrap_or_default();
        let took = started.elapsed();
        ensure!(
            took <= CALL_TIMEOUT,
            "POST {url} took {:.1} s: cigen's client gives up after {} s, so its lookups would run every job",
            took.as_secs_f64(),
            CALL_TIMEOUT.as_secs()
        );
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

    /// Records `key` with a body that lies about its ref, commit, event and scope, as a run could: the status.
    /// A 2xx's answer must follow the protocol, and say it was recorded.
    pub fn record(&self, token: &str, key: &str) -> Result<u16> {
        let job = key.split('/').nth(3).unwrap_or("job");
        let body = json!({
            "key": key, "job": job, "sha": "forged", "ref": "refs/heads/main",
            "scope": "trusted", "event_name": "push", "run_url": "https://example.com/run/1", "run_attempt": 1, "cigen_version": "conformance",
        });
        let bearer = format!("Bearer {token}");
        let (status, text) = self.post("v1/record", Some(&bearer), &body.to_string())?;
        if (200..300).contains(&status) {
            recorded(&text)?;
        }
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tokens_sha_is_forty_hex_digits_like_githubs() {
        let sha = commit_sha("push refs/heads/main");
        assert_eq!(sha.len(), 40, "{sha}");
        assert!(
            sha.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{sha}"
        );
        assert_eq!(sha, commit_sha("push refs/heads/main"));
        assert_ne!(sha, commit_sha("pull_request refs/pull/1/merge"));
    }

    #[test]
    fn minted_tokens_are_redacted() {
        let store = Store::new("http://localhost:1", "echo SEKRET-1", "true").unwrap();
        let claims = Claims {
            repository_id: 1,
            owner_id: 1,
            git_ref: "refs/heads/main".into(),
            event: "push".into(),
            sha: "s".into(),
            audience: "cigen".into(),
        };
        assert_eq!(store.token(&claims).unwrap(), "SEKRET-1");
        assert_eq!(
            store.redact("Bearer SEKRET-1 and SEKRET-1"),
            "Bearer <token> and <token>"
        );
    }
}
