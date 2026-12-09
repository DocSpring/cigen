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
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What tests change about the answers.
#[derive(Debug, Default)]
pub(crate) struct Shaping {
    /// Answer every request with this status, and no runs.
    pub status: Option<u16>,
    /// The most runs on one page, below GitHub's `per_page`.
    pub page_size: Option<usize>,
    /// Run objects added to the record's, for a client's defensive checks (GitHub lists only
    /// the repository's own runs here, so none of another repository).
    pub extra_runs: Vec<Value>,
    /// Runs listed as still in progress, whatever they concluded.
    pub in_progress: BTreeSet<i64>,
    /// Answer every request (after the token check) with status 200 and this body as it is.
    pub body: Option<String>,
    /// Wait this long before answering, as a stalled API does.
    pub stall: Option<std::time::Duration>,
}

#[derive(Default)]
pub(crate) struct Shared {
    /// Each live token, with whether it may read the Actions API.
    tokens: BTreeMap<String, bool>,
    pub shaping: Shaping,
    /// The repository's id, as its runs carry it.
    pub repository_id: u64,
    /// The server's own base URL, for the `Link` header.
    pub url: String,
    pub default_branch: String,
}

pub(crate) struct ApiServer {
    pub url: String,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    port: u16,
}

impl ApiServer {
    /// Serves the runs in the SQLite record at `db`, of the repository at `repo` with id
    /// `repository_id` and default branch `default_branch`.
    pub fn start(db: &Path, repo: &Path, repository_id: u64, default_branch: &str) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").context("binding mockci's API port")?;
        let port = listener.local_addr()?.port();
        let url = format!("http://127.0.0.1:{port}");
        let shared = Arc::new(Mutex::new(Shared {
            repository_id,
            url: url.clone(),
            default_branch: default_branch.to_string(),
            ..Shared::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (thread_shared, thread_stop) = (shared.clone(), stop.clone());
        let (db, repo) = (db.to_path_buf(), repo.to_path_buf());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if thread_stop.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    let _ = serve(stream, &db, &repo, &thread_shared);
                }
            }
        });
        Ok(Self {
            url,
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
    pub fn shape(&self, change: impl FnOnce(&mut Shaping)) {
        change(&mut self.lock().shaping);
    }

    pub fn set_repository_id(&self, id: u64) {
        self.lock().repository_id = id;
    }

    pub fn set_default_branch(&self, branch: &str) {
        self.lock().default_branch = branch.to_string();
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

fn serve(stream: TcpStream, db: &Path, repo: &Path, shared: &Mutex<Shared>) -> Result<()> {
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
    let (status, body, link, stall) = {
        let shared = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let (status, body, link) = respond(target, authorization.as_deref(), &shared, db, repo);
        (status, body, link, shared.shaping.stall)
    };
    if let Some(stall) = stall {
        std::thread::sleep(stall);
    }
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
        400 => "Bad Request",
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
    repo: &Path,
) -> (u16, String, Option<String>) {
    let Some(can_read) = token.and_then(|token| shared.tokens.get(token)) else {
        return (401, message("Bad credentials"), None);
    };
    if !can_read {
        return (403, message("Resource not accessible by integration"), None);
    }
    if let Some(status) = shared.shaping.status {
        return (status, message("mockci was told to fail"), None);
    }
    if let Some(body) = &shared.shaping.body {
        return (200, body.clone(), None);
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let answer = crate::api_runs::respond(path, query, shared, db, repo);
    (answer.status, answer.body, answer.link)
}
