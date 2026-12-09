//! A GitHub Actions run read through the REST API: the run, its attempt's jobs with their steps,
//! and the workflow file at the run's commit (for `needs`). The API's base is `GITHUB_API_URL`
//! (`https://api.github.com` unless set, as on GitHub Enterprise), and the token, from `GH_TOKEN`
//! or `GITHUB_TOKEN`, goes only to a base that may carry one: HTTPS, or plain HTTP to this machine.

pub use super::run_ref::RunRef;
use super::{Job, Needs, Run, workflow_needs};
use answer::{Answer, api_message, encode, encode_path, hint};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::time::Duration;

mod answer;
mod parse;

use parse::{job, text_of, time};

/// The API's base when `GITHUB_API_URL` isn't set.
pub const DEFAULT_API: &str = "https://api.github.com";

/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(60);

/// How many jobs a page lists, the API's most.
const PER_PAGE: usize = 100;

/// The largest answer read: a run's page of jobs with their steps is well under it.
const MAX_BODY: u64 = 32 * 1024 * 1024;

/// The most pages of jobs read: 100,000 jobs, far past GitHub's limit on a run's jobs.
const MAX_PAGES: usize = 1000;

/// What `cigen trace` read: the run, its jobs, the workflow's needs, and what it couldn't read.
pub struct Read {
    pub run: Run,
    pub jobs: Vec<Job>,
    pub needs: Needs,
    /// Why the workflow file couldn't be read, so the critical path is only the last job
    pub no_needs: Option<String>,
    /// What else the trace may be missing (jobs the API didn't list)
    pub warnings: Vec<String>,
}

/// The API client: its base, and the token when one is set and the base may carry it.
pub struct Client {
    base: String,
    token: Option<String>,
    agent: ureq::Agent,
}

impl Client {
    /// From the environment: `GITHUB_API_URL`, and `GH_TOKEN` or `GITHUB_TOKEN`.
    pub fn from_env() -> Result<Self> {
        let base = std::env::var("GITHUB_API_URL")
            .ok()
            .filter(|base| !base.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API.to_string());
        let token = ["GH_TOKEN", "GITHUB_TOKEN"].iter().find_map(|name| {
            let token = std::env::var(name).ok()?;
            let token = token.trim();
            (!token.is_empty()).then(|| (*name, token.to_string()))
        });
        if let Some((name, token)) = &token {
            ensure!(
                token.chars().all(|c| c.is_ascii_graphic()),
                "`{name}` is malformed: a token is one word of printable characters"
            );
        }
        Self::new(&base, token.map(|(_, token)| token))
    }

    pub fn new(base: &str, token: Option<String>) -> Result<Self> {
        let base = base.trim_end_matches('/').to_string();
        if token.is_some() {
            ensure!(
                crate::store::may_carry_token(&base),
                "`GITHUB_API_URL` (`{base}`) can't carry the token: it must be HTTPS, or plain HTTP \
                 to localhost, 127.0.0.1 or [::1], with no user info"
            );
        }
        let mut config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .max_redirects(0)
            .http_status_as_error(false);
        if base.starts_with("http://") {
            config = config.proxy(None);
        }
        Ok(Self {
            base,
            token,
            agent: config.build().into(),
        })
    }

    /// GET `<base><path>`.
    fn get(&self, path: &str, accept: &str) -> Result<Answer> {
        let url = format!("{}{path}", self.base);
        let mut request = self
            .agent
            .get(&url)
            .header("Accept", accept)
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "cigen-trace");
        if let Some(token) = &self.token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        let mut response = request.call().with_context(|| format!("GET {url}"))?;
        let status = response.status().as_u16();
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::to_string)
        };
        let location = header("location");
        let remaining = header("x-ratelimit-remaining").and_then(|value| value.parse().ok());
        let reset = header("x-ratelimit-reset").and_then(|value| value.parse().ok());
        let text = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .with_context(|| format!("reading the answer to GET {url}"))?;
        Ok(Answer {
            status,
            text,
            location,
            remaining,
            reset,
        })
    }

    /// GET a JSON document, failing with what to do on an error status.
    fn json(&self, path: &str) -> Result<Value> {
        let answer = self.get(path, "application/vnd.github+json")?;
        if answer.status != 200 {
            bail!(
                "GET {}{path} answered {} {}: {}",
                self.base,
                answer.status,
                api_message(&answer.text),
                hint(&answer, self.token.is_some())
            );
        }
        serde_json::from_str(&answer.text)
            .with_context(|| format!("GET {}{path} answered with text that isn't JSON", self.base))
    }

    /// The run, every job of its attempt, and the workflow's needs.
    pub fn read(&self, run: &RunRef) -> Result<Read> {
        let repo = &run.repo;
        // An attempt the URL names is read as it was: its own start, status and commit, not the
        // latest attempt's.
        let info = match run.attempt {
            Some(attempt) => self.json(&format!(
                "/repos/{repo}/actions/runs/{}/attempts/{attempt}",
                run.id
            ))?,
            None => self.json(&format!("/repos/{repo}/actions/runs/{}", run.id))?,
        };
        let attempt = run
            .attempt
            .or_else(|| info.get("run_attempt").and_then(Value::as_u64))
            .unwrap_or(1);
        // Time zero: when this attempt started, so a rerun's jobs don't start hours in.
        let created = time(info.get("run_started_at"))
            .or_else(|| time(info.get("created_at")))
            .context("the run has no `run_started_at` or `created_at`")?;
        let in_progress = info
            .get("status")
            .and_then(Value::as_str)
            .is_some_and(|status| status != "completed");
        let workflow = text_of(&info, "name");
        let mut title = format!(
            "{workflow} #{}",
            info.get("run_number")
                .and_then(Value::as_u64)
                .unwrap_or(run.id)
        );
        if attempt > 1 {
            title.push_str(&format!(" (attempt {attempt})"));
        }
        let mut jobs = Vec::new();
        let mut warnings = Vec::new();
        let mut total = None;
        for page in 1..=MAX_PAGES + 1 {
            ensure!(
                page <= MAX_PAGES,
                "the run lists more than {} jobs",
                MAX_PAGES * PER_PAGE
            );
            let listed = self.json(&format!(
                "/repos/{repo}/actions/runs/{}/attempts/{attempt}/jobs?per_page={PER_PAGE}&page={page}",
                run.id
            ))?;
            let batch = listed
                .get("jobs")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            total = listed.get("total_count").and_then(Value::as_u64).or(total);
            let count = batch.len();
            jobs.extend(batch.iter().map(|value| job(value, created)));
            // Only a short page is the last: `total_count` may be missing or stale.
            if count < PER_PAGE {
                break;
            }
        }
        if let Some(total) = total
            && total != jobs.len() as u64
        {
            warnings.push(format!(
                "the API counts {total} jobs in this attempt but listed {}, so the trace may be missing some",
                jobs.len()
            ));
        }
        let (needs, no_needs) = match self.needs(repo, &info) {
            Ok(needs) => (needs, None),
            Err(error) => (Needs::default(), Some(format!("{error:#}"))),
        };
        Ok(Read {
            run: Run {
                title,
                created,
                in_progress,
                now: jiff::Timestamp::now().as_microsecond(),
            },
            jobs,
            needs,
            no_needs,
            warnings,
        })
    }

    /// The needs in the run's workflow file, at the run's commit.
    fn needs(&self, repo: &str, info: &Value) -> Result<Needs> {
        let path = text_of(info, "path");
        let sha = text_of(info, "head_sha");
        ensure!(
            !path.is_empty() && !sha.is_empty(),
            "the run names no workflow file"
        );
        // A run of a reusable or dynamic workflow names it with `@<ref>`.
        let path = path.split('@').next().unwrap_or_default();
        let answer = self.get(
            &format!(
                "/repos/{repo}/contents/{}?ref={}",
                encode_path(path),
                encode(&sha)
            ),
            "application/vnd.github.raw+json",
        )?;
        ensure!(
            answer.status == 200,
            "GET the workflow file `{path}` answered {}",
            answer.status
        );
        workflow_needs(&answer.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_never_goes_to_plain_http_elsewhere() {
        assert!(Client::new("http://example.com", Some("t".into())).is_err());
        assert!(Client::new("http://127.0.0.1:9", Some("t".into())).is_ok());
        assert!(Client::new("http://example.com", None).is_ok());
    }
}
