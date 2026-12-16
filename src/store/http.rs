//! The HTTP pass-record protocol (DIRECTION.md, "The protocol"), which VisualCI implements and
//! `crates/passstore` serves in tests:
//!
//! ```text
//! POST <base>/v1/lookup  {"keys": [...]}  → 200 {"passed": [{"key", "scope", "sha", ...}]}
//! POST <base>/v1/record  {"key", "job", "sha", "ref", ...}  → 201, or 200 if already there
//! ```
//!
//! Every way a lookup can go wrong is an error, which the caller reads as "no passes", so every
//! job runs: a store that's down or doesn't answer in time, a redirect (never followed), any
//! status but 2xx (whatever its body says), a body that isn't the protocol's JSON, a pass for a
//! key nobody asked about, the same key twice, and a scope other than `trusted` or `ref`. There
//! are no retries. A token goes only over HTTPS or plain HTTP to this machine, never to a URL
//! with user info, and plain HTTP ignores the environment's proxy. A record fails the same ways; a 429 or `"recorded": false` is the store
//! saying it won't keep the pass (over quota), which is `Recorded::No`, not an error.

use super::{PassKey, PassRecord, PassStore, Recorded, RunIdentity};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::{Duration, Instant};

/// The longest one call may take.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// The longest a whole lookup may take, over every batch: past it, every job is a miss.
pub const LOOKUP_DEADLINE: Duration = Duration::from_secs(10);
/// The most keys one lookup call may ask about.
pub const MAX_LOOKUP_KEYS: usize = 256;
/// The most a response body may hold.
const MAX_BODY: u64 = 4 * 1024 * 1024;

/// How the store knows which repository and scope a request is for.
#[derive(Clone, PartialEq, Eq)]
pub enum Auth {
    /// The run's GitHub OIDC token (audience `cigen`), sent as `Authorization: Bearer`: the
    /// store reads the repository, ref and event from its claims, and decides the scope.
    Token(String),
    /// No token (a fork pull request): lookups name the repository, and the store answers with
    /// trusted passes only if the repository is public. Never records.
    Anonymous { repository_id: u64 },
}

/// Never prints the token.
impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Token(_) => f.write_str("Token(<redacted>)"),
            Self::Anonymous { repository_id } => f
                .debug_struct("Anonymous")
                .field("repository_id", repository_id)
                .finish(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct HttpStore {
    base: String,
    auth: Auth,
    call_timeout: Duration,
    deadline: Duration,
}

/// An agent that follows no redirects, so a store can't send a request, or its token, to
/// another server, and gives up after `timeout`. `direct` ignores `HTTP_PROXY` and `ALL_PROXY`,
/// for plain HTTP to this machine, so a proxy never sees what goes over it unencrypted.
pub(super) fn agent(timeout: Duration, direct: bool) -> ureq::Agent {
    let mut config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(0)
        .http_status_as_error(false);
    if direct {
        config = config.proxy(None);
    }
    config.build().into()
}

/// Whether `url` may carry a token: HTTPS, or plain HTTP to this machine.
pub fn may_carry_token(url: &str) -> bool {
    let Ok(uri) = url.parse::<ureq::http::Uri>() else {
        return false;
    };
    let Some(authority) = uri.authority() else {
        return false;
    };
    // `http://localhost@evil.com` is a request to evil.com.
    if authority.as_str().contains('@') {
        return false;
    }
    match uri.scheme_str() {
        Some("https") => true,
        Some("http") => is_this_machine(authority.host()),
        _ => false,
    }
}

/// Whether `host`, as a URI spells it, is this machine.
fn is_this_machine(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1")
}

impl HttpStore {
    /// A store at `base` (paths are relative to it: `<base>/v1/lookup`).
    pub fn new(base: &str, auth: Auth) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            auth,
            call_timeout: CALL_TIMEOUT,
            deadline: LOOKUP_DEADLINE,
        }
    }

    /// Overrides `CALL_TIMEOUT` and `LOOKUP_DEADLINE`.
    pub fn with_timeouts(mut self, call: Duration, deadline: Duration) -> Self {
        self.call_timeout = call;
        self.deadline = deadline;
        self
    }

    pub(super) fn auth(&self) -> &Auth {
        &self.auth
    }

    /// One call's limit: the call timeout, within the lookup deadline.
    pub(super) fn lookup_timeout(&self) -> Duration {
        self.call_timeout.min(self.deadline)
    }

    /// POSTs `body` to `<base>/<path>`, taking at most `timeout`: the status and parsed body.
    pub(super) fn post(&self, path: &str, body: &Value, timeout: Duration) -> Result<(u16, Value)> {
        let url = format!("{}/{path}", self.base);
        let direct = url.starts_with("http://");
        let mut request = agent(timeout, direct)
            .post(&url)
            .header("Content-Type", "application/json");
        if let Auth::Token(token) = &self.auth {
            ensure!(
                may_carry_token(&url),
                "the store's URL `{}` can't carry the run's token: it must be HTTPS, or plain HTTP to \
                 localhost, 127.0.0.1 or [::1], with no user info",
                self.base
            );
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let mut response = request
            .send(body.to_string())
            .with_context(|| format!("POST {url}"))?;
        let status = response.status().as_u16();
        ensure!(
            !(300..400).contains(&status),
            "POST {url} answered {status}, a redirect, which cigen doesn't follow"
        );
        let text = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .with_context(|| format!("reading the answer to POST {url}"))?;
        let parsed = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text)
                .map_err(|_| anyhow!("POST {url} answered {status} with a body that isn't JSON"))?
        };
        Ok((status, parsed))
    }

    fn lookup_batch(
        &self,
        keys: &[PassKey],
        timeout: Duration,
    ) -> Result<BTreeMap<PassKey, PassRecord>> {
        let mut body = json!({ "keys": keys.iter().map(PassKey::as_str).collect::<Vec<_>>() });
        if let Auth::Anonymous { repository_id } = self.auth {
            body["repository_id"] = json!(repository_id);
        }
        let (status, answer) = self.post("v1/lookup", &body, timeout)?;
        ensure!(
            (200..300).contains(&status),
            "the store answered the lookup with {status}"
        );
        let asked: BTreeSet<&PassKey> = keys.iter().collect();
        let passed = answer["passed"]
            .as_array()
            .ok_or_else(|| anyhow!("the store's lookup answer has no `passed` list"))?;
        let mut found = BTreeMap::new();
        for pass in passed {
            let (key, record) = parse_pass(pass)?;
            if !asked.contains(&key) {
                bail!("the store answered with a pass for `{key}`, which nobody asked about");
            }
            if found.contains_key(&key) {
                bail!("the store answered with two passes for `{key}`");
            }
            // A tokenless lookup reads trusted passes only: a store that sends another is wrong.
            if matches!(self.auth, Auth::Anonymous { .. }) && record.scope != "trusted" {
                continue;
            }
            found.insert(key, record);
        }
        Ok(found)
    }
}

/// One entry of a lookup's `passed` list: being listed is the pass. `key`, `scope`, `sha` and
/// `ref` are required strings; the rest are kept when they're there.
fn parse_pass(pass: &Value) -> Result<(PassKey, PassRecord)> {
    let required = |field: &str| {
        pass[field]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| anyhow!("a pass in the store's answer has no string `{field}`"))
    };
    let key = PassKey::parse(&required("key")?)?;
    let scope = required("scope")?;
    if scope != "trusted" && scope != "ref" {
        bail!("the store's pass for `{key}` has scope `{scope}`, not `trusted` or `ref`");
    }
    let optional = |field: &str| match &pass[field] {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    };
    let record = PassRecord {
        job: String::new(),
        scope,
        sha: required("sha")?,
        git_ref: required("ref")?,
        run_url: optional("run_url"),
        recorded_at: optional("recorded_at"),
        cigen_version: optional("cigen_version"),
    };
    Ok((key, record))
}

impl PassStore for HttpStore {
    fn lookup(
        &self,
        _run: &RunIdentity,
        keys: &[PassKey],
    ) -> Result<BTreeMap<PassKey, PassRecord>> {
        let unique: Vec<PassKey> = keys
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let start = Instant::now();
        let mut found = BTreeMap::new();
        for batch in unique.chunks(MAX_LOOKUP_KEYS) {
            let left = self
                .deadline
                .checked_sub(start.elapsed())
                .filter(|left| !left.is_zero())
                .ok_or_else(|| anyhow!("the lookup ran past its {:?} deadline", self.deadline))?;
            found.extend(self.lookup_batch(batch, left.min(self.call_timeout))?);
        }
        Ok(found)
    }

    fn record(&self, run: &RunIdentity, key: &PassKey, record: &PassRecord) -> Result<Recorded> {
        if !run.may_record() {
            bail!(
                "a `{}` run doesn't record passes: only push, pull_request, merge_group, workflow_dispatch and schedule runs do",
                run.event
            );
        }
        if let Auth::Anonymous { .. } = self.auth {
            bail!("a run without an OIDC token doesn't record passes");
        }
        let body = json!({
            "key": key.as_str(),
            "job": record.job,
            "sha": run.sha,
            "ref": run.git_ref,
            "run_url": run.run_url,
            "run_attempt": run.run_attempt,
            "cigen_version": run.cigen_version,
        });
        let (status, answer) = self.post("v1/record", &body, self.call_timeout)?;
        if status == 429 {
            return Ok(Recorded::No(
                "the store is over its quota or rate limit (429)".into(),
            ));
        }
        ensure!(
            (200..300).contains(&status),
            "the store answered the record of `{key}` with {status}"
        );
        // No body, or an object without `recorded`, means it was kept.
        let recorded = match &answer {
            Value::Null => None,
            Value::Object(object) => object.get("recorded"),
            other => bail!("the store answered the record with `{other}`, not an object"),
        };
        match recorded {
            None | Some(Value::Bool(true)) => Ok(Recorded::Yes),
            Some(Value::Bool(false)) => Ok(Recorded::No(
                "the store didn't keep it (`\"recorded\": false`: over its quota)".into(),
            )),
            Some(other) => bail!("the store's `recorded` is `{other}`, not true or false"),
        }
    }
}
