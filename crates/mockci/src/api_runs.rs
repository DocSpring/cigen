//! The answer of mockci's list-workflow-runs endpoint (`crate::api`), as strict as GitHub or
//! stricter: a filter it doesn't model is an error rather than ignored, an unknown workflow is
//! 404, and the `Link` header keeps every filter.

use crate::api::Shared;
use crate::api_query::{link, parse_query};
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

/// The repository a fork's pull request comes from, as its runs' `head_repository`.
const FORK: (u64, &str) = (4_000_000_001, "mockci-fork/repo");

pub(crate) struct Answer {
    pub status: u16,
    pub body: String,
    pub link: Option<String>,
}

fn error(status: u16, text: &str) -> Answer {
    Answer {
        status,
        body: json!({ "message": text }).to_string(),
        link: None,
    }
}

/// The answer to `GET <path>?<query>`, for a token that may read runs.
pub(crate) fn respond(path: &str, query: &str, shared: &Shared, db: &Path, repo: &Path) -> Answer {
    let repository_id = shared.repository_id;
    let rest = path
        .strip_prefix("/repos/mockci/repo/actions/workflows/")
        .or_else(|| {
            path.strip_prefix(&format!("/repositories/{repository_id}/actions/workflows/"))
        });
    let Some(workflow) = rest.and_then(|rest| rest.strip_suffix("/runs")) else {
        return error(404, "Not Found");
    };
    let query = match parse_query(query) {
        Ok(query) => query,
        Err(text) => return error(400, &text),
    };
    let known = known_workflows(db, repo, &shared.default_branch);
    let Some(file) = known
        .iter()
        .find(|path| file_of(path) == workflow || workflow_id(path).to_string() == workflow)
    else {
        return error(404, "Not Found");
    };
    let get = |name: &str| {
        query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, v)| v.as_str())
    };
    let mut runs = match recorded_runs(
        db,
        file_of(file),
        repository_id,
        &shared.shaping.in_progress,
    ) {
        Ok(runs) => runs,
        Err(error_) => return error(500, &format!("{error_:#}")),
    };
    runs.extend(shared.shaping.extra_runs.iter().cloned());
    runs.retain(|run| {
        let same_file = run["path"].as_str().map(file_of) == Some(file_of(file));
        let field = |name: &str| get(name).is_none_or(|wanted| run[name].as_str() == Some(wanted));
        same_file && field("event") && field("head_sha")
    });
    runs.sort_by_key(|run| std::cmp::Reverse(run["id"].as_i64().unwrap_or(0)));
    let number = |name: &str, default: usize| match get(name) {
        None => Ok(default),
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| format!("`{name}` isn't a number")),
    };
    let (per_page, page) = match (number("per_page", 30), number("page", 1)) {
        (Ok(per_page), Ok(page)) => (per_page, page),
        (Err(text), _) | (_, Err(text)) => return error(400, &text),
    };
    let per_page = per_page
        .clamp(1, 100)
        .min(shared.shaping.page_size.unwrap_or(100));
    let page = page.max(1);
    let total = runs.len();
    let shown: Vec<Value> = runs
        .into_iter()
        .skip((page - 1) * per_page)
        .take(per_page)
        .collect();
    let last = total.div_ceil(per_page).max(1);
    let base = format!(
        "{}/repositories/{repository_id}/actions/workflows/{workflow}/runs",
        shared.url
    );
    Answer {
        status: 200,
        body: json!({ "total_count": total, "workflow_runs": shown }).to_string(),
        link: link(&base, &query, page, last),
    }
}

fn file_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A workflow's numeric id: stable, from its path.
fn workflow_id(path: &str) -> u64 {
    // FNV-1a, kept to nine digits.
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    100_000_000 + hash % 900_000_000
}

/// The workflows GitHub knows: those at the default branch, and any that ran.
fn known_workflows(db: &Path, repo: &Path, default_branch: &str) -> BTreeSet<String> {
    let mut known: BTreeSet<String> = crate::git::run(
        &[
            "ls-tree",
            "--name-only",
            default_branch,
            ".github/workflows/",
        ],
        repo,
    )
    .map(|listing| listing.lines().map(str::to_string).collect())
    .unwrap_or_default();
    if let Ok(conn) = Connection::open(db)
        && let Ok(mut statement) = conn.prepare("SELECT DISTINCT workflow FROM runs")
        && let Ok(rows) = statement.query_map([], |row| row.get::<_, String>(0))
    {
        known.extend(rows.flatten());
    }
    known
}

/// `seconds` after the simulation's start (2026-01-01T00:00:00Z), as GitHub writes a time.
fn timestamp(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400) + 20_454; // days from 1970-01-01 to 2026-01-01
    let secs = seconds.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// The record's runs of the workflow file `file`, as GitHub lists them, with the fields mockci
/// models (MOCK_CI.md). A workflow its event didn't trigger has no run.
fn recorded_runs(
    db: &Path,
    file: &str,
    repository_id: u64,
    in_progress: &BTreeSet<i64>,
) -> Result<Vec<Value>> {
    let conn = Connection::open(db)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    let mut statement = conn.prepare(
        "SELECT r.id, r.workflow, r.event, r.sha, r.git_ref, r.conclusion, r.started_at, r.fork,
                COALESCE((SELECT MAX(attempt) FROM jobs WHERE jobs.run_id = r.id), 1)
         FROM runs r
         WHERE (r.conclusion IS NULL OR r.conclusion != 'not-triggered')
           AND (r.workflow = ?1 OR r.workflow LIKE ?2)",
    )?;
    let repository = json!({ "id": repository_id, "full_name": "mockci/repo" });
    let rows = statement.query_map(params![file, format!("%/{file}")], |row| {
        let id: i64 = row.get(0)?;
        let path: String = row.get(1)?;
        let event: String = row.get(2)?;
        let git_ref: String = row.get(4)?;
        let conclusion: Option<String> = row.get(5)?;
        let created = timestamp(row.get(6)?);
        let fork: bool = row.get(7)?;
        let attempt: i64 = row.get(8)?;
        let running = conclusion.is_none() || in_progress.contains(&id);
        let head_repository = if fork {
            json!({ "id": FORK.0, "full_name": FORK.1 })
        } else {
            repository.clone()
        };
        Ok(json!({
            "id": id,
            "workflow_id": workflow_id(&path),
            "run_number": id,
            "path": path,
            "event": event,
            "head_sha": row.get::<_, String>(3)?,
            "head_branch": git_ref.strip_prefix("refs/heads/").unwrap_or(&git_ref),
            "status": if running { "in_progress" } else { "completed" },
            "conclusion": if running { None } else { conclusion },
            "run_attempt": attempt,
            "created_at": created,
            "run_started_at": created,
            "pull_requests": [],
            "url": format!("https://api.github.com/repos/mockci/repo/actions/runs/{id}"),
            "html_url": format!("https://github.com/mockci/repo/actions/runs/{id}"),
            "repository": repository,
            "head_repository": head_repository,
        }))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timestamp_is_counted_from_the_start_of_2026() {
        assert_eq!(timestamp(0), "2026-01-01T00:00:00Z");
        assert_eq!(timestamp(86_400 * 59 + 3_661), "2026-03-01T01:01:01Z");
    }
}
