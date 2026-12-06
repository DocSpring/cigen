//! The S3 pass-record store (DIRECTION.md, "S3/R2 and Redis"): a pass is one object, at
//! `<prefix><repository>/<pass key>`, in an S3-compatible bucket (AWS S3, Cloudflare R2, MinIO), whose JSON body
//! names its own key and who recorded it. Only a trusted run holds a key that can write, so every
//! pass in the bucket is trusted; a lifecycle rule on the bucket expires them.
//!
//! Requests are presigned with rusty-s3 (path-style URLs, SigV4) and sent with the same ureq
//! agent as the HTTP store: no redirects, 2 seconds per call, one deadline for a whole lookup. A
//! signed URL is a credential while it lasts, so errors name the object, never the URL.
//!
//! A lookup asks for each key's object, a few at a time. A 200 whose body is this key's record is
//! a pass; 404 is a miss, and so is 403, which S3 answers for a missing object when the key may
//! not list the bucket. Anything else fails the whole lookup (every job runs): a 5xx, a redirect,
//! a timeout, a body that isn't this key's record, or every key refused, which means the key can't
//! read at all.

use super::http::agent;
use super::{CALL_TIMEOUT, LOOKUP_DEADLINE};
use super::{PassKey, PassRecord, PassStore, Recorded, RunIdentity, may_carry_token};
use anyhow::{Context, Result, anyhow, bail, ensure};
use rusty_s3::{Bucket, Credentials, S3Action as _, UrlStyle};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How many objects a lookup asks for at once.
const PARALLEL: usize = 8;
/// The most a pass's object may hold: a record is a few hundred bytes.
const MAX_OBJECT: u64 = 64 * 1024;
/// How long a signed URL stays valid: a call never takes longer.
const SIGNED_FOR: Duration = Duration::from_secs(60);

/// Where the passes live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Location {
    /// `https://…`, or plain HTTP to this machine; `None` for AWS's own regional endpoint
    pub endpoint: Option<String>,
    pub bucket: String,
    /// `auto` for R2; an AWS region otherwise
    pub region: String,
    /// Put before every pass's repository: `ci/` stores `ci/<repository>/cigen/1/0/test/<hash>`
    pub prefix: String,
    /// The repository whose passes these are (GitHub's repository id, which a rename keeps):
    /// repositories sharing a bucket and prefix never read each other's passes
    pub repository: String,
}

/// An access key. Never printed.
#[derive(Clone)]
pub struct S3Credentials {
    id: String,
    secret: String,
}

impl S3Credentials {
    pub fn new(id: &str, secret: &str) -> Self {
        Self {
            id: id.to_string(),
            secret: secret.to_string(),
        }
    }
}

impl fmt::Debug for S3Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("S3Credentials(<redacted>)")
    }
}

#[derive(Debug, Clone)]
pub struct S3Store {
    bucket: Bucket,
    /// `<prefix><repository>/`, before every pass key.
    prefix: String,
    credentials: S3Credentials,
    /// Plain HTTP to this machine: bypass any proxy in the environment.
    direct: bool,
    call_timeout: Duration,
    deadline: Duration,
}

/// What one object's answer means.
enum Answer {
    Pass(PassRecord),
    Missing,
    Refused,
    Failed(String),
}

impl S3Store {
    pub fn new(location: &S3Location, credentials: S3Credentials) -> Result<Self> {
        let endpoint = match &location.endpoint {
            Some(endpoint) => endpoint.trim_end_matches('/').to_string(),
            None => format!("https://s3.{}.amazonaws.com", location.region),
        };
        let repository = &location.repository;
        ensure!(
            !repository.is_empty()
                && repository
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')),
            "the repository `{repository}` can't name a folder of passes: use its id (`github.repository_id`)"
        );
        ensure!(
            may_carry_token(&endpoint),
            "the S3 endpoint `{endpoint}` can't carry the bucket's keys: use an `https://` URL with no user info (plain `http://` only to localhost)"
        );
        let url: url::Url = endpoint
            .parse()
            .with_context(|| format!("the S3 endpoint `{endpoint}` isn't a URL"))?;
        let direct = url.scheme() == "http";
        let bucket = Bucket::new(
            url,
            UrlStyle::Path,
            location.bucket.clone(),
            location.region.clone(),
        )
        .map_err(|error| anyhow!("the S3 bucket `{}`: {error}", location.bucket))?;
        Ok(Self {
            bucket,
            prefix: format!("{}{repository}/", location.prefix),
            credentials,
            direct,
            call_timeout: CALL_TIMEOUT,
            deadline: LOOKUP_DEADLINE,
        })
    }

    /// Overrides `CALL_TIMEOUT` and `LOOKUP_DEADLINE`.
    pub fn with_timeouts(mut self, call: Duration, deadline: Duration) -> Self {
        self.call_timeout = call;
        self.deadline = deadline;
        self
    }

    fn object(&self, key: &PassKey) -> String {
        format!("{}{key}", self.prefix)
    }

    fn rusty_credentials(&self) -> Credentials {
        Credentials::new(self.credentials.id.clone(), self.credentials.secret.clone())
    }

    /// One object's answer, within `timeout`.
    fn fetch(&self, key: &PassKey, timeout: Duration) -> Answer {
        let object = self.object(key);
        let credentials = self.rusty_credentials();
        let url = self
            .bucket
            .get_object(Some(&credentials), &object)
            .sign(SIGNED_FOR);
        let mut response = match agent(timeout, self.direct).get(url.as_str()).call() {
            Ok(response) => response,
            Err(error) => return Answer::Failed(format!("`{object}`: {}", describe(&error))),
        };
        let status = response.status().as_u16();
        match status {
            200 => {}
            404 => return Answer::Missing,
            403 => return Answer::Refused,
            300..400 => {
                return Answer::Failed(format!(
                    "`{object}`: S3 answered {status}, a redirect, which cigen doesn't follow"
                ));
            }
            _ => return Answer::Failed(format!("`{object}`: S3 answered {status}")),
        }
        let body = match response
            .body_mut()
            .with_config()
            .limit(MAX_OBJECT)
            .read_to_string()
        {
            Ok(body) => body,
            Err(error) => {
                return Answer::Failed(format!("`{object}`: reading it: {}", describe(&error)));
            }
        };
        match parse_record(key, &body) {
            Some(record) => Answer::Pass(record),
            None => Answer::Failed(format!(
                "`{object}` isn't the record of `{key}`: a pass's object holds JSON naming its own key"
            )),
        }
    }
}

/// The record in `body`, if it's a JSON object whose `key` is `key`.
fn parse_record(key: &PassKey, body: &str) -> Option<PassRecord> {
    let value: Value = serde_json::from_str(body).ok()?;
    if value.get("key")?.as_str()? != key.as_str() {
        return None;
    }
    let text = |name: &str| {
        value
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Some(PassRecord {
        job: text("job"),
        scope: "trusted".into(),
        sha: text("sha"),
        git_ref: text("ref"),
        run_url: text("run_url"),
        recorded_at: text("recorded_at"),
        cigen_version: text("cigen_version"),
    })
}

/// A transport error without its URL, which holds the signature.
fn describe(error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "timed out".into(),
        ureq::Error::Io(error) => format!("a TLS or connection error ({})", error.kind()),
        ureq::Error::BodyExceedsLimit(limit) => format!("the body is over {limit} bytes"),
        ureq::Error::ConnectionFailed => "the connection failed".into(),
        ureq::Error::HostNotFound => "the host wasn't found".into(),
        _ => "the request failed".into(),
    }
}

impl PassStore for S3Store {
    fn lookup(
        &self,
        _run: &RunIdentity,
        keys: &[PassKey],
    ) -> Result<BTreeMap<PassKey, PassRecord>> {
        let start = Instant::now();
        let next = AtomicUsize::new(0);
        let answers: Mutex<Vec<Option<Answer>>> =
            Mutex::new((0..keys.len()).map(|_| None).collect());
        std::thread::scope(|scope| {
            for _ in 0..PARALLEL.min(keys.len()) {
                scope.spawn(|| {
                    loop {
                        let index = next.fetch_add(1, Ordering::SeqCst);
                        let Some(key) = keys.get(index) else {
                            break;
                        };
                        let left = self.deadline.saturating_sub(start.elapsed());
                        let answer = if left.is_zero() {
                            Answer::Failed(format!(
                                "`{}`: past the lookup's deadline",
                                self.object(key)
                            ))
                        } else {
                            self.fetch(key, self.call_timeout.min(left))
                        };
                        answers.lock().unwrap()[index] = Some(answer);
                    }
                });
            }
        });
        ensure!(
            start.elapsed() <= self.deadline,
            "the lookup took longer than {:?}",
            self.deadline
        );
        let answers = answers.into_inner().unwrap();
        let mut found = BTreeMap::new();
        let mut refused = 0;
        let mut failures = Vec::new();
        for (key, answer) in keys.iter().zip(answers) {
            match answer {
                Some(Answer::Pass(record)) => {
                    found.insert(key.clone(), record);
                }
                Some(Answer::Missing) => {}
                Some(Answer::Refused) => refused += 1,
                Some(Answer::Failed(why)) => failures.push(why),
                None => failures.push(format!("`{}`: never asked", self.object(key))),
            }
        }
        if let Some(first) = failures.first() {
            bail!(
                "{first}{}",
                match failures.len() {
                    1 => String::new(),
                    n => format!(" (and {} more)", n - 1),
                }
            );
        }
        if !keys.is_empty() && refused == keys.len() {
            bail!(
                "S3 refused every key (403): the key can't read the bucket. Give it `s3:GetObject` (and `s3:ListBucket`, so a missing pass is a 404), and check its secret"
            );
        }
        Ok(found)
    }

    fn record(&self, run: &RunIdentity, key: &PassKey, record: &PassRecord) -> Result<Recorded> {
        let object = self.object(key);
        let body = json!({
            "key": key.as_str(),
            "job": record.job,
            "sha": run.sha,
            "ref": run.git_ref,
            "run_url": run.run_url,
            "run_attempt": run.run_attempt,
            "cigen_version": run.cigen_version,
            "recorded_at": jiff::Timestamp::now().to_string(),
        })
        .to_string();
        let credentials = self.rusty_credentials();
        let url = self
            .bucket
            .put_object(Some(&credentials), &object)
            .sign(SIGNED_FOR);
        let response = agent(self.call_timeout, self.direct)
            .put(url.as_str())
            .header("content-type", "application/json")
            .send(body.as_bytes())
            .map_err(|error| anyhow!("recording `{object}`: {}", describe(&error)))?;
        match response.status().as_u16() {
            200..300 => Ok(Recorded::Yes),
            403 => bail!(
                "S3 refused to record `{object}` (403): this key may only read. Only a push to a trusted branch names the environment holding the write key"
            ),
            status => bail!("recording `{object}`: S3 answered {status}"),
        }
    }
}
