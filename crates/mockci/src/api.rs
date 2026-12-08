//! A fake of the one GitHub REST endpoint a job may ask about its own repository's runs:
//! `GET {GITHUB_API_URL}/repos/mockci/repo/actions/workflows/{file}/runs`, with the `event`,
//! `head_sha`, `per_page` and `page` filters, newest run first. It answers from the simulator's
//! own record of runs, on a local port, so a job never reaches the real API: every job gets
//! `GITHUB_API_URL` pointing here.
//!
//! Each job gets a token (`github.token`, `secrets.GITHUB_TOKEN`) that works while the job runs.
//! A token without `actions: read` gets 403, as GitHub answers ("Resource not accessible by
//! integration"); an unknown token gets 401. Tests shape the answers with `Simulator::api_*`:
//! an error status, a smaller page, runs from elsewhere (another repository's, a fork's), or a
//! run still in progress.

use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What tests change about the answers.
#[derive(Debug, Default)]
pub(crate) struct Faults {
    /// Answer every request with this status, and no runs.
    pub status: Option<u16>,
    /// The most runs on one page, below GitHub's `per_page`.
    pub page_size: Option<usize>,
    /// Run objects added to the record's, as GitHub would list them.
    pub extra_runs: Vec<Value>,
    /// Runs listed as still in progress, whatever they concluded.
    pub in_progress: BTreeSet<i64>,
}

#[derive(Default)]
struct Shared {
    /// Each live token, with whether it may read the Actions API.
    tokens: BTreeMap<String, bool>,
    faults: Faults,
    /// The repository's id, as its runs carry it.
    repository_id: u64,
}

pub(crate) struct ApiServer {
    pub url: String,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    port: u16,
}

impl ApiServer {
    /// Serves the runs in the SQLite record at `db`, of the repository with id `repository_id`.
    pub fn start(db: &Path, repository_id: u64) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").context("binding mockci's API port")?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Mutex::new(Shared {
            repository_id,
            ..Shared::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_shared, thread_stop, db) = (shared.clone(), stop.clone(), db.to_path_buf());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if thread_stop.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    let _ = serve(stream, &db, &thread_shared);
                }
            }
        });
        Ok(Self {
            url: format!("http://127.0.0.1:{port}"),
            shared,
            stop,
            port,
        })
    }

    /// Lets `token` call the API until `revoke`, reading runs if `actions_read`.
    pub fn grant(&self, token: &str, actions_read: bool) {
        self.lock().tokens.insert(token.to_string(), actions_read);
    }

    /// Whether `token` is live (`None` if not), and may read the Actions API.
    pub fn can_read(&self, token: &str) -> Option<bool> {
        self.lock().tokens.get(token).copied()
    }

    pub fn revoke(&self, token: &str) {
        self.lock().tokens.remove(token);
    }

    /// Changes what the API answers from now on.
    pub fn faults(&self, change: impl FnOnce(&mut Faults)) {
        change(&mut self.lock().faults);
    }

    pub fn set_repository_id(&self, id: u64) {
        self.lock().repository_id = id;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop so it sees the flag.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// A job's token for as long as the guard lives.
pub(crate) struct Grant<'a> {
    api: &'a ApiServer,
    token: String,
}

impl<'a> Grant<'a> {
    pub fn new(api: &'a ApiServer, token: String, actions_read: bool) -> Self {
        api.grant(&token, actions_read);
        Self { api, token }
    }
}

impl Drop for Grant<'_> {
    fn drop(&mut self) {
        self.api.revoke(&self.token);
    }
}

/// A job's token, which only this simulator's API accepts.
pub(crate) fn token(run_id: i64, attempt: u32, job_row: i64) -> String {
    format!("ghs_mockci_{run_id}_{attempt}_{job_row}")
}

fn serve(stream: TcpStream, db: &Path, shared: &Mutex<Shared>) -> Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let mut authorization = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("authorization")
        {
            authorization = value.split_whitespace().nth(1).map(str::to_string);
        }
    }
    let target = request.split_whitespace().nth(1).unwrap_or_default();
    let (status, body, link) = {
        let shared = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        respond(target, authorization.as_deref(), &shared, db)
    };
    let mut response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        reason(status),
        body.len()
    );
    if let Some(link) = link {
        response.push_str(&format!("Link: {link}\r\n"));
    }
    response.push_str("\r\n");
    let mut stream = stream;
    stream.write_all(response.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    Ok(())
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    }
}

fn message(text: &str) -> String {
    json!({ "message": text }).to_string()
}

/// The status, body and `Link` header for a request to `target`.
fn respond(
    target: &str,
    token: Option<&str>,
    shared: &Shared,
    db: &Path,
) -> (u16, String, Option<String>) {
    let Some(can_read) = token.and_then(|token| shared.tokens.get(token)) else {
        return (401, message("Bad credentials"), None);
    };
    if !can_read {
        return (403, message("Resource not accessible by integration"), None);
    }
    if let Some(status) = shared.faults.status {
        return (status, message("mockci was told to fail"), None);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let Some(file) = path
        .strip_prefix("/repos/mockci/repo/actions/workflows/")
        .and_then(|rest| rest.strip_suffix("/runs"))
    else {
        return (404, message("Not Found"), None);
    };
    let query: BTreeMap<&str, &str> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let mut runs = match recorded_runs(db, file, shared.repository_id, &shared.faults.in_progress) {
        Ok(runs) => runs,
        Err(error) => return (500, message(&format!("{error:#}")), None),
    };
    runs.extend(shared.faults.extra_runs.iter().cloned());
    runs.retain(|run| {
        let file_matches = run["path"]
            .as_str()
            .is_some_and(|path| path.rsplit('/').next() == Some(file));
        let field = |name: &str, key: &str| {
            query
                .get(name)
                .is_none_or(|wanted| run[key].as_str() == Some(wanted))
        };
        file_matches && field("event", "event") && field("head_sha", "head_sha")
    });
    runs.sort_by_key(|run| std::cmp::Reverse(run["id"].as_i64().unwrap_or(0)));
    let per_page = query
        .get("per_page")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(30)
        .clamp(1, 100)
        .min(shared.faults.page_size.unwrap_or(100));
    let page = query
        .get("page")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let total = runs.len();
    let shown: Vec<Value> = runs
        .into_iter()
        .skip((page - 1) * per_page)
        .take(per_page)
        .collect();
    let link = (page * per_page < total).then(|| {
        format!(
            "<{path}?per_page={per_page}&page={}>; rel=\"next\"",
            page + 1
        )
    });
    let body = json!({ "total_count": total, "workflow_runs": shown }).to_string();
    (200, body, link)
}

/// The record's runs of the workflow file `file`, as GitHub lists them. A workflow its event
/// didn't trigger has no run.
fn recorded_runs(
    db: &Path,
    file: &str,
    repository_id: u64,
    in_progress: &BTreeSet<i64>,
) -> Result<Vec<Value>> {
    let conn = Connection::open(db)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    let mut statement = conn.prepare(
        "SELECT r.id, r.workflow, r.event, r.sha, r.git_ref, r.conclusion,
                COALESCE((SELECT MAX(attempt) FROM jobs WHERE jobs.run_id = r.id), 1)
         FROM runs r
         WHERE (r.conclusion IS NULL OR r.conclusion != 'not-triggered')
           AND (r.workflow = ?1 OR r.workflow LIKE ?2)",
    )?;
    let repository = json!({ "id": repository_id, "full_name": "mockci/repo" });
    let rows = statement.query_map(params![file, format!("%/{file}")], |row| {
        let id: i64 = row.get(0)?;
        let path: String = row.get(1)?;
        let git_ref: String = row.get(4)?;
        let conclusion: Option<String> = row.get(5)?;
        let attempt: i64 = row.get(6)?;
        let running = conclusion.is_none() || in_progress.contains(&id);
        Ok(json!({
            "id": id,
            "path": path,
            "event": row.get::<_, String>(2)?,
            "head_sha": row.get::<_, String>(3)?,
            "head_branch": git_ref.strip_prefix("refs/heads/").unwrap_or(&git_ref),
            "status": if running { "in_progress" } else { "completed" },
            "conclusion": if running { None } else { conclusion },
            "run_attempt": attempt,
            "repository": repository,
            "head_repository": repository,
        }))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
