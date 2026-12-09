//! A GitHub Actions run read through the REST API: the run, its attempt's jobs with their steps,
//! and the workflow file at the run's commit (for `needs`). The API's base is `GITHUB_API_URL`
//! (`https://api.github.com` unless set, as on GitHub Enterprise), and the token, from `GH_TOKEN`
//! or `GITHUB_TOKEN`, goes only to a base that may carry one: HTTPS, or plain HTTP to this machine.

use super::{Job, Needs, Run, Step, workflow_needs};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::time::Duration;

/// The API's base when `GITHUB_API_URL` isn't set.
pub const DEFAULT_API: &str = "https://api.github.com";

/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(60);

/// How many jobs a page lists, the API's most.
const PER_PAGE: usize = 100;

/// The largest answer read: a run's page of jobs with their steps is well under it.
const MAX_BODY: u64 = 32 * 1024 * 1024;

/// Which run to read: `owner/repo`, the run's ID, and an attempt (the run's latest when `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRef {
    pub repo: String,
    pub id: u64,
    pub attempt: Option<u64>,
}

impl RunRef {
    /// A run's page (`https://github.com/<owner>/<repo>/actions/runs/<id>`, with
    /// `/attempts/<n>` or `/job/<id>` after it), or its ID with `repo` naming the repository.
    pub fn parse(text: &str, repo: Option<&str>) -> Result<Self> {
        let text = text.trim();
        if let Ok(id) = text.parse::<u64>() {
            let repo = repo.context(
                "a run's ID alone doesn't say which repository it's in: add `--repo <owner>/<repo>`, \
                 or give the run's URL",
            )?;
            ensure!(
                valid_repo(repo),
                "`--repo` must be `<owner>/<repo>`, not `{repo}`"
            );
            return Ok(Self {
                repo: repo.to_string(),
                id,
                attempt: None,
            });
        }
        let path = text
            .split_once("://")
            .map_or(text, |(_, rest)| rest)
            .split(['?', '#'])
            .next()
            .unwrap_or_default();
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let shape = || {
            anyhow::anyhow!(
                "`{text}` isn't a run: give its URL (`https://github.com/<owner>/<repo>/actions/runs/<id>`) \
                 or its ID with `--repo`"
            )
        };
        let [_host, owner, name, "actions", "runs", id, rest @ ..] = parts.as_slice() else {
            return Err(shape());
        };
        let id = id.parse::<u64>().map_err(|_| shape())?;
        let repo = format!("{owner}/{name}");
        ensure!(
            valid_repo(&repo),
            "`{text}` doesn't name a repository as `<owner>/<repo>`"
        );
        let attempt = match rest {
            ["attempts", attempt, ..] => Some(attempt.parse::<u64>().map_err(|_| shape())?),
            _ => None,
        };
        Ok(Self { repo, id, attempt })
    }
}

fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let ok = |part: Option<&str>| {
        part.is_some_and(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

/// What `cigen trace` read: the run, its jobs, the workflow's needs, and what it couldn't read.
pub struct Read {
    pub run: Run,
    pub jobs: Vec<Job>,
    pub needs: Needs,
    /// Why the workflow file couldn't be read, so the critical path is only the last job
    pub no_needs: Option<String>,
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
            std::env::var(name)
                .ok()
                .filter(|token| !token.trim().is_empty())
        });
        Self::new(&base, token)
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

    /// GET `<base><path>`: the status and the body's text.
    fn get(&self, path: &str, accept: &str) -> Result<(u16, String)> {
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
        let text = response
            .body_mut()
            .with_config()
            .limit(MAX_BODY)
            .read_to_string()
            .with_context(|| format!("reading the answer to GET {url}"))?;
        Ok((status, text))
    }

    /// GET a JSON document, failing with what to do on an error status.
    fn json(&self, path: &str) -> Result<Value> {
        let (status, text) = self.get(path, "application/vnd.github+json")?;
        if status != 200 {
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|body| {
                    body.get("message")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .unwrap_or_default();
            let hint = match status {
                401 => "the token isn't valid: set `GH_TOKEN` (`GH_TOKEN=$(gh auth token)`)",
                403 | 404 if self.token.is_none() => {
                    "a private repository's runs need a token: set `GH_TOKEN` (`GH_TOKEN=$(gh auth token)`)"
                }
                403 => "the token can't read the repository's Actions, or its rate limit is spent",
                404 => "there's no such run, or the token can't see the repository",
                _ => "GitHub's API failed",
            };
            bail!(
                "GET {}{path} answered {status} {message}: {hint}",
                self.base
            );
        }
        serde_json::from_str(&text)
            .with_context(|| format!("GET {}{path} answered with text that isn't JSON", self.base))
    }

    /// The run, every job of its attempt, and the workflow's needs.
    pub fn read(&self, run: &RunRef) -> Result<Read> {
        let repo = &run.repo;
        let info = self.json(&format!("/repos/{repo}/actions/runs/{}", run.id))?;
        let attempt = run
            .attempt
            .or_else(|| info.get("run_attempt").and_then(Value::as_u64))
            .unwrap_or(1);
        let created = time(info.get("created_at")).context("the run has no `created_at`")?;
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
        for page in 1.. {
            let listed = self.json(&format!(
                "/repos/{repo}/actions/runs/{}/attempts/{attempt}/jobs?per_page={PER_PAGE}&page={page}",
                run.id
            ))?;
            let batch = listed
                .get("jobs")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let total = listed
                .get("total_count")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let count = batch.len();
            jobs.extend(batch.iter().map(job));
            if count < PER_PAGE || jobs.len() >= total {
                break;
            }
        }
        let (needs, no_needs) = match self.needs(repo, &info) {
            Ok(needs) => (needs, None),
            Err(error) => (Needs::default(), Some(format!("{error:#}"))),
        };
        Ok(Read {
            run: Run { title, created },
            jobs,
            needs,
            no_needs,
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
        let (status, text) = self.get(
            &format!("/repos/{repo}/contents/{path}?ref={sha}"),
            "application/vnd.github.raw+json",
        )?;
        ensure!(
            status == 200,
            "GET the workflow file `{path}` answered {status}"
        );
        workflow_needs(&text)
    }
}

fn text_of(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// An API timestamp (`2026-12-09T01:02:03Z`) in microseconds since the Unix epoch.
fn time(value: Option<&Value>) -> Option<i64> {
    let text = value?.as_str()?;
    text.parse::<jiff::Timestamp>()
        .ok()
        .map(|time| time.as_microsecond())
}

fn job(value: &Value) -> Job {
    let steps = value
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .map(|step| Step {
                    name: text_of(step, "name"),
                    started: time(step.get("started_at")),
                    completed: time(step.get("completed_at")),
                    conclusion: text_of(step, "conclusion"),
                })
                .collect()
        })
        .unwrap_or_default();
    let created = time(value.get("created_at"))
        .or_else(|| time(value.get("started_at")))
        .unwrap_or(0);
    Job {
        name: text_of(value, "name"),
        created,
        started: time(value.get("started_at")),
        completed: time(value.get("completed_at")),
        conclusion: text_of(value, "conclusion"),
        runner: text_of(value, "runner_name"),
        url: text_of(value, "html_url"),
        steps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_by_url_or_by_id_and_repo() {
        let url = RunRef::parse("https://github.com/o/r/actions/runs/42", None).unwrap();
        assert_eq!(
            url,
            RunRef {
                repo: "o/r".into(),
                id: 42,
                attempt: None
            }
        );
        let attempt = RunRef::parse(
            "https://github.com/o/r/actions/runs/42/attempts/3?pr=1",
            None,
        )
        .unwrap();
        assert_eq!(attempt.attempt, Some(3));
        let job = RunRef::parse("github.com/o/r/actions/runs/42/job/7", None).unwrap();
        assert_eq!((job.id, job.attempt), (42, None));
        let id = RunRef::parse("42", Some("o/r")).unwrap();
        assert_eq!(id.repo, "o/r");
        for bad in [
            "42",
            "https://github.com/o/r/pull/1",
            "https://github.com/o/r/actions/runs/x",
        ] {
            assert!(RunRef::parse(bad, None).is_err(), "{bad}");
        }
        assert!(RunRef::parse("42", Some("o/r/x")).is_err());
        assert!(RunRef::parse("42", Some("../x")).is_err());
    }

    #[test]
    fn a_token_never_goes_to_plain_http_elsewhere() {
        assert!(Client::new("http://example.com", Some("t".into())).is_err());
        assert!(Client::new("http://127.0.0.1:9", Some("t".into())).is_ok());
        assert!(Client::new("http://example.com", None).is_ok());
    }
}
