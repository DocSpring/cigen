//! A file of an action from another repository, as it is at a commit (#851): the action's
//! `action.yml` and its Dockerfile, to find the image a Docker action runs. A commit's files
//! never change, so each is fetched once per process, whatever ref led to the commit.
//!
//! - From the run's own server (`GITHUB_SERVER_URL`, `<server>/<repo>/raw/<commit>/<path>`),
//!   then github.com (`raw.githubusercontent.com`) when that has no such file. Unlike a ref, a
//!   commit names its files exactly, so the copy on either server is the one the runner runs.
//! - `CIGEN_ACTIONS_TOKEN` goes to the first server only, as with refs.
//! - Each request shares the 2 s and 10 s limits of the ref lookups; an answer over 1 MB is
//!   refused.

use super::{GITHUB, SPENT, TOKEN_VAR, time_left};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A `file://` JSON object that stands in for every server (tests, or a machine with no
/// network): `owner/repo@commit` → an object of path → text. `"*"` holds the files of any
/// commit it doesn't list, by file name in whatever directory. A path its object leaves out
/// isn't there.
const STAND_IN_VAR: &str = "CIGEN_ACTION_FILES";
/// The most a file may hold: an `action.yml` or a Dockerfile takes a few kilobytes.
const MOST: u64 = 1 << 20;

/// Each file's fetch, once per process, by `owner/repo@commit:path`.
static FETCHED: Mutex<BTreeMap<String, Result<Option<String>, String>>> =
    Mutex::new(BTreeMap::new());

/// The text of `path` in `repository` (`owner/repo`) at `commit`, `None` if it has no such
/// file, or why it couldn't be fetched.
pub(in crate::hashing::floating) fn at_commit(
    repository: &str,
    commit: &str,
    path: &str,
) -> Result<Option<String>, String> {
    if let Some(url) = std::env::var(STAND_IN_VAR)
        .ok()
        .filter(|url| !url.is_empty())
    {
        return from_stand_in(&url, repository, commit, path);
    }
    let key = format!("{repository}@{commit}:{path}");
    if let Some(known) = FETCHED.lock().unwrap().get(&key) {
        return known.clone();
    }
    let fetched = fetch(repository, commit, path);
    FETCHED.lock().unwrap().insert(key, fetched.clone());
    fetched
}

fn from_stand_in(
    url: &str,
    repository: &str,
    commit: &str,
    path: &str,
) -> Result<Option<String>, String> {
    let file = url
        .strip_prefix("file://")
        .ok_or_else(|| format!("`{STAND_IN_VAR}` must be a file:// URL, got `{url}`"))?;
    let text = std::fs::read_to_string(file).map_err(|error| format!("reading {file}: {error}"))?;
    let commits: BTreeMap<String, BTreeMap<String, String>> = serde_json::from_str(&text)
        .map_err(|error| format!("{file} isn't a JSON object of files by commit: {error}"))?;
    if let Some(files) = commits.get(&format!("{repository}@{commit}")) {
        return Ok(files.get(path).cloned());
    }
    let files = (commits.get("*"))
        .ok_or_else(|| format!("{file} has no files for `{repository}@{commit}`"))?;
    let name = path.rsplit('/').next().unwrap_or(path);
    Ok(files.get(name).cloned())
}

/// Asks the run's own server, then github.com when it has no such file.
fn fetch(repository: &str, commit: &str, path: &str) -> Result<Option<String>, String> {
    let own = std::env::var("GITHUB_SERVER_URL")
        .ok()
        .map(|url| url.trim_end_matches('/').to_string())
        .filter(|url| !url.is_empty() && url != GITHUB);
    let mut token = std::env::var(TOKEN_VAR)
        .ok()
        .filter(|token| !token.is_empty());
    let mut urls: Vec<String> = (own.iter())
        .map(|server| format!("{server}/{repository}/raw/{commit}/{path}"))
        .collect();
    urls.push(format!(
        "https://raw.githubusercontent.com/{repository}/{commit}/{path}"
    ));
    for url in urls {
        let Some(timeout) = time_left() else {
            return Err(format!(
                "cigen stopped fetching action files after {} s of requests",
                super::DEADLINE.as_secs()
            ));
        };
        let started = Instant::now();
        let answer = get(&url, token.take().as_deref(), timeout);
        *SPENT.lock().unwrap() += started.elapsed();
        match answer {
            Ok(Some(text)) => return Ok(Some(text)),
            Ok(None) => {}
            Err(error) => return Err(format!("{error:#}")),
        }
    }
    Ok(None)
}

/// The text at `url`, or `None` for a 404.
fn get(url: &str, token: Option<&str>, timeout: Duration) -> Result<Option<String>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .into();
    let mut builder = agent.get(url);
    if let Some(token) = token {
        builder = builder.header("Authorization", format!("token {token}"));
    }
    let mut response = builder.call().with_context(|| format!("fetching {url}"))?;
    match response.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        401 | 403 => {
            bail!("{url} needs credentials (the action may be private: set `{TOKEN_VAR}`)")
        }
        status => bail!("{url} answered {status}"),
    }
    let text = response
        .body_mut()
        .with_config()
        .limit(MOST)
        .read_to_string()
        .with_context(|| format!("reading {url} (at most {MOST} bytes)"))?;
    Ok(Some(text))
}
