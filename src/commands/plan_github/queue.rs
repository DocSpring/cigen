//! `main` after the queue: on a push to the default branch, the planner counts a job as passed
//! when the merge group that tested this exact commit recorded it (DIRECTION.md, "Merge
//! queues"). Under a merge queue a job the pull request changed would otherwise run on the
//! pull request, in the merge group and again on `main`.
//!
//! The merge group's gate uploads `cigen-passes-<run attempt>`: a `<job> <hash>` line for each
//! job it recorded, so every rule the gate applies (every step passed, the job's toolchains
//! checked, its producers ran) applies here too. On `main`, `cigen plan --github-queue-run`
//! asks the Actions API for that run, the pinned `actions/download-artifact` fetches the file,
//! and `--github-decide --queue-passes` counts a line only when its hash is exactly the one the
//! planner computed for the job. Everything fails open: any doubt, and the job runs.
//!
//! A run counts only when all of these hold, checked here rather than trusted to the API's
//! filters: its event is `merge_group`, its head is this commit, it ran this workflow file, in
//! this repository (by id, the run's and its head's), and it concluded `success`. Of those, the
//! newest wins.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// How long the lookup may take, all requests together.
const DEADLINE: Duration = Duration::from_secs(20);

/// What a push needs to find its merge group's run, from the job's environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    pub repository: String,
    pub repository_id: u64,
    pub sha: String,
    /// The workflow file's path, `.github/workflows/<file>`.
    pub path: String,
}

impl Wanted {
    /// From `GITHUB_REPOSITORY`, `GITHUB_REPOSITORY_ID`, `GITHUB_SHA` and `GITHUB_WORKFLOW_REF`
    /// (`<owner>/<repo>/<path>@<ref>`).
    pub fn from_env(env: impl Fn(&str) -> String) -> Result<Self> {
        let repository = env("GITHUB_REPOSITORY");
        let repository_id = env("GITHUB_REPOSITORY_ID")
            .parse()
            .context("GITHUB_REPOSITORY_ID isn't a number")?;
        let workflow_ref = env("GITHUB_WORKFLOW_REF");
        let path = workflow_ref
            .strip_prefix(&format!("{repository}/"))
            .and_then(|rest| rest.split_once('@'))
            .map(|(path, _)| path.to_string())
            .filter(|path| path.starts_with(".github/workflows/"))
            .with_context(|| {
                format!("GITHUB_WORKFLOW_REF ({workflow_ref}) isn't a workflow of {repository}")
            })?;
        let sha = env("GITHUB_SHA");
        if repository.is_empty() || sha.is_empty() {
            bail!("GITHUB_REPOSITORY or GITHUB_SHA is empty");
        }
        Ok(Self {
            repository,
            repository_id,
            sha,
            path,
        })
    }

    fn file(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// The run whose passes count: its id and the artifact its last attempt's gate uploaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Found {
    pub run_id: u64,
    pub artifact: String,
}

/// Of `runs` (the API's `workflow_runs`), the newest that may count, if any.
pub(super) fn choose(runs: &[Value], wanted: &Wanted) -> Option<Found> {
    let id_of = |value: &Value| value.as_u64();
    runs.iter()
        .filter(|run| {
            run["event"] == "merge_group"
                && run["head_sha"].as_str() == Some(wanted.sha.as_str())
                && run["path"].as_str() == Some(wanted.path.as_str())
                && id_of(&run["repository"]["id"]) == Some(wanted.repository_id)
                && id_of(&run["head_repository"]["id"]) == Some(wanted.repository_id)
                && run["status"] == "completed"
                && run["conclusion"] == "success"
        })
        .filter_map(|run| Some((id_of(&run["id"])?, id_of(&run["run_attempt"])?)))
        .max()
        .map(|(run_id, attempt)| Found {
            run_id,
            artifact: format!("cigen-passes-{attempt}"),
        })
}

/// Asks the Actions API for the merge group runs of this commit. `Err` says why it couldn't
/// tell, which the caller turns into a warning: the jobs run.
pub(super) fn find(api: &str, token: &str, wanted: &Wanted) -> Result<Option<Found>> {
    if token.is_empty() {
        bail!("no token was given (CIGEN_GITHUB_TOKEN)");
    }
    if !cigen::store::may_carry_token(api) {
        bail!("GITHUB_API_URL ({api}) is neither HTTPS nor this machine, so the token isn't sent");
    }
    let url = format!(
        "{}/repos/{}/actions/workflows/{}/runs?event=merge_group&head_sha={}&per_page=100",
        api.trim_end_matches('/'),
        wanted.repository,
        wanted.file(),
        wanted.sha
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(DEADLINE))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "cigen")
        .call()
        .map_err(|error| anyhow::anyhow!("the request failed: {error}"))?;
    let status = response.status().as_u16();
    if status == 403 || status == 401 {
        bail!(
            "the Actions API answered {status}: the planner's token needs `actions: read`, which cigen gives its plan job; a token another `permissions` block narrowed can't read runs"
        );
    }
    if status != 200 {
        bail!("the Actions API answered {status}");
    }
    // More runs than one page for one commit: too many to be sure which counts.
    let next = response
        .headers()
        .get_all("link")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|link| link.contains("rel=\"next\""));
    if next {
        bail!("more than 100 merge group runs for this commit, so none is trusted");
    }
    let text = response
        .body_mut()
        .read_to_string()
        .context("reading the Actions API's answer")?;
    let body: Value = serde_json::from_str(&text).context("the Actions API's answer isn't JSON")?;
    let runs = body["workflow_runs"]
        .as_array()
        .context("the Actions API's answer has no `workflow_runs`")?;
    Ok(choose(runs, wanted))
}

/// The `<job> <hash>` lines of the passes file at `path`, or `Err` when it isn't one. A missing
/// file is no passes (`Ok` of nothing): the merge group recorded none, or the download failed.
pub(super) fn read_passes(path: &Path) -> Result<BTreeMap<String, String>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let mut passes = BTreeMap::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let mut words = line.split(' ');
        let (Some(job), Some(hash), None) = (words.next(), words.next(), words.next()) else {
            bail!("a line isn't `<job> <hash>`: {line:?}");
        };
        let plain = |word: &str| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        };
        if !plain(job) || !plain(hash) {
            bail!("a line isn't `<job> <hash>`: {line:?}");
        }
        if passes.insert(job.to_string(), hash.to_string()).is_some() {
            bail!("job `{job}` is listed twice");
        }
    }
    Ok(passes)
}

/// `--github-queue-run`'s outputs: `run_id` and `artifact` when a run may count, nothing (with
/// a warning saying why, when something went wrong) otherwise. Never an error: the jobs run.
pub(super) fn outputs() -> Vec<(String, String)> {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let api = match env("GITHUB_API_URL") {
        api if api.is_empty() => "https://api.github.com".to_string(),
        api => api,
    };
    let found =
        Wanted::from_env(env).and_then(|wanted| find(&api, &env("CIGEN_GITHUB_TOKEN"), &wanted));
    match found {
        Ok(Some(found)) => {
            println!(
                "cigen plan: merge group run {} tested this commit; its passes are in {}",
                found.run_id, found.artifact
            );
            vec![
                ("run_id".into(), found.run_id.to_string()),
                ("artifact".into(), found.artifact),
            ]
        }
        Ok(None) => {
            println!(
                "cigen plan: no merge group run that concluded success tested this commit, so no job counts a pass from one"
            );
            Vec::new()
        }
        Err(error) => {
            println!(
                "::warning title=cigen plan::couldn't look for the merge group that tested this commit, so no job counts a pass from one: {error:#}"
            );
            Vec::new()
        }
    }
}

/// The planned jobs whose line in the passes file at `path` holds exactly their `hashes`
/// entry, each with `run` (the run the file came from). A file that isn't one counts nothing.
pub(super) fn queued(
    path: &Path,
    run: &str,
    hashes: &BTreeMap<String, String>,
    planned: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let passes = match read_passes(path) {
        Ok(passes) => passes,
        Err(error) => {
            println!(
                "::warning title=cigen plan::the merge group's passes file isn't one, so no job counts a pass from it: {error:#}"
            );
            return BTreeMap::new();
        }
    };
    planned
        .keys()
        .filter(|job| {
            let hash = hashes.get(*job).map(String::as_str).unwrap_or_default();
            !hash.is_empty() && passes.get(*job).map(String::as_str) == Some(hash)
        })
        .map(|job| (job.clone(), run.to_string()))
        .collect()
}

/// Where `--github-hashes` leaves each job's hash for `--github-decide` in the same job, which
/// reads it for the merge group's passes when no `--hash` is given: one `<job> <hash>` line each,
/// rather than a `--hash` line a job in the generated workflow (#490).
fn hashes_file(runner_temp: &str) -> std::path::PathBuf {
    Path::new(runner_temp).join("cigen").join("plan-hashes")
}

/// Writes `hash_<job>` outputs to [`hashes_file`] under `$RUNNER_TEMP`. Only a warning when it
/// can't: the plan then counts no job's merge group pass, and every job runs as usual.
pub(super) fn write_hashes(outputs: &[(String, String)]) {
    if let Ok(temp) = std::env::var("RUNNER_TEMP")
        && let Err(error) = write_hashes_in(&temp, outputs)
    {
        println!(
            "::warning title=cigen plan::couldn't leave the jobs' hashes for the plan step, so no job counts a merge group's pass: {error:#}"
        );
    }
}

fn write_hashes_in(runner_temp: &str, outputs: &[(String, String)]) -> Result<()> {
    let lines: String = outputs
        .iter()
        .filter_map(|(name, hash)| Some(format!("{} {hash}\n", name.strip_prefix("hash_")?)))
        .collect();
    let path = hashes_file(runner_temp);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(&path, lines).with_context(|| format!("writing {}", path.display()))
}

/// The hashes [`write_hashes`] left, or none: a missing or malformed file counts no job.
pub(super) fn read_hashes() -> BTreeMap<String, String> {
    std::env::var("RUNNER_TEMP")
        .map(|temp| read_hashes_in(&temp))
        .unwrap_or_default()
}

fn read_hashes_in(runner_temp: &str) -> BTreeMap<String, String> {
    // The same `<job> <hash>` lines as a passes file.
    read_passes(&hashes_file(runner_temp)).unwrap_or_default()
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
