//! `cigen trace` against a stand-in for GitHub's REST API (`GITHUB_API_URL`): it reads the run,
//! every page of its attempt's jobs and the workflow file at the run's commit, sends the token,
//! and writes a Chrome trace whose critical path follows the workflow's `needs`.

mod support;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const WORKFLOW: &str =
    "jobs:\n  build:\n    runs-on: x\n  test:\n    needs: build\n    runs-on: x\n";

/// A request the stand-in saw: its path and its `Authorization` header.
type Seen = Arc<Mutex<Vec<(String, Option<String>)>>>;

fn at(seconds: i64) -> String {
    let time = jiff::Timestamp::from_second(1_800_000_000 + seconds).unwrap();
    time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn job(name: &str, started: i64, completed: i64) -> Value {
    json!({
        "name": name, "created_at": at(0), "started_at": at(started), "completed_at": at(completed),
        "conclusion": "success", "runner_name": "GitHub Actions 1", "html_url": "https://example.invalid",
        "steps": [{ "name": "Run", "started_at": at(started), "completed_at": at(completed), "conclusion": "success" }],
    })
}

/// The answer to `path` with its extra headers: [`answer`]'s, and the review's edge cases (#511).
fn answer_with_headers(path: &str) -> (u16, String, String) {
    // Run 44: a rerun still in progress, time zero at its attempt's start (an hour after the run
    // was created), 150 jobs on two pages with no `total_count`.
    if path == "/repos/o/r/actions/runs/44" {
        let run = json!({
            "name": "CI", "run_number": 8, "run_attempt": 1, "created_at": at(0),
            "run_started_at": at(3600), "status": "in_progress",
            "path": ".github/workflows/ci.yml", "head_sha": "abc123",
        });
        return (200, run.to_string(), String::new());
    }
    if let Some(page) =
        path.strip_prefix("/repos/o/r/actions/runs/44/attempts/1/jobs?per_page=100&page=")
    {
        let range = match page {
            "1" => 0..100,
            "2" => 100..150,
            _ => 0..0,
        };
        let listed: Vec<Value> = range.map(|n| job(&format!("j{n}"), 3601, 3700)).collect();
        return (200, json!({ "jobs": listed }).to_string(), String::new());
    }
    // Run 48's first attempt, named by its URL: it started at 100 s; the latest (attempt 2)
    // started an hour later, and isn't served, so reading it fails the test.
    if path == "/repos/o/r/actions/runs/48/attempts/1" {
        let run = json!({
            "name": "CI", "run_number": 10, "run_attempt": 1, "created_at": at(0),
            "run_started_at": at(100), "status": "completed",
            "path": ".github/workflows/ci.yml", "head_sha": "abc123",
        });
        return (200, run.to_string(), String::new());
    }
    if path == "/repos/o/r/actions/runs/48/attempts/1/jobs?per_page=100&page=1" {
        let listed = vec![job("build", 101, 110)];
        return (
            200,
            json!({ "total_count": 1, "jobs": listed }).to_string(),
            String::new(),
        );
    }
    // Run 45 counts 5 jobs and lists 2.
    if path == "/repos/o/r/actions/runs/45" {
        let run = json!({
            "name": "CI", "run_number": 9, "run_attempt": 1, "created_at": at(0),
            "path": ".github/workflows/ci.yml", "head_sha": "abc123",
        });
        return (200, run.to_string(), String::new());
    }
    if path == "/repos/o/r/actions/runs/45/attempts/1/jobs?per_page=100&page=1" {
        let listed = vec![job("build", 1, 10), job("test", 12, 30)];
        return (
            200,
            json!({ "total_count": 5, "jobs": listed }).to_string(),
            String::new(),
        );
    }
    // Run 46 moved: the repository was renamed.
    if path == "/repos/o/r/actions/runs/46" {
        let moved = "Location: https://api.example.invalid/repositories/1/actions/runs/46\r\n";
        return (
            301,
            json!({ "message": "Moved Permanently" }).to_string(),
            moved.to_string(),
        );
    }
    // Run 47: the rate limit for requests without a token is spent.
    if path == "/repos/o/r/actions/runs/47" {
        let limit = "x-ratelimit-remaining: 0\r\nx-ratelimit-reset: 1800003600\r\n";
        let body = json!({ "message": "API rate limit exceeded" }).to_string();
        return (403, body, limit.to_string());
    }
    let (status, body) = answer(path);
    (status, body, String::new())
}

/// The answer to `path`: the run, its jobs (101, on two pages), and the workflow file.
fn answer(path: &str) -> (u16, String) {
    let jobs = "/repos/o/r/actions/runs/42/attempts/2/jobs?per_page=100&page=";
    if path == "/repos/o/r/actions/runs/42" {
        let run = json!({
            "name": "CI", "run_number": 7, "run_attempt": 2, "created_at": at(0),
            "path": ".github/workflows/ci.yml", "head_sha": "abc123",
        });
        return (200, run.to_string());
    }
    if let Some(page) = path.strip_prefix(jobs) {
        let listed: Vec<Value> = match page {
            "1" => std::iter::once(job("build", 1, 10))
                .chain((0..99).map(|n| job(&format!("test ({n})"), 12, 20 + n)))
                .collect(),
            "2" => vec![job("late", 2, 5)],
            _ => Vec::new(),
        };
        return (
            200,
            json!({ "total_count": 101, "jobs": listed }).to_string(),
        );
    }
    // Run 43's workflow file is gone.
    if path == "/repos/o/r/actions/runs/43" {
        let run = json!({
            "name": "Nightly", "run_number": 3, "run_attempt": 1, "created_at": at(0),
            "path": ".github/workflows/gone.yml", "head_sha": "abc123",
        });
        return (200, run.to_string());
    }
    if path == "/repos/o/r/actions/runs/43/attempts/1/jobs?per_page=100&page=1" {
        let listed = vec![job("build", 1, 10), job("test", 12, 30)];
        return (200, json!({ "total_count": 2, "jobs": listed }).to_string());
    }
    if path == "/repos/o/r/contents/.github/workflows/ci.yml?ref=abc123" {
        return (200, WORKFLOW.to_string());
    }
    (404, json!({ "message": "Not Found" }).to_string())
}

/// Serves [`answer`] on 127.0.0.1, keeping each connection open for the next request.
fn serve() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Arc::default();
    let record = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let record = record.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut stream = stream;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let path = line
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or_default()
                        .to_string();
                    let mut auth = None;
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).unwrap();
                        let header = header.trim_end();
                        if header.is_empty() {
                            break;
                        }
                        if let Some((name, value)) = header.split_once(':')
                            && name.eq_ignore_ascii_case("authorization")
                        {
                            auth = Some(value.trim().to_string());
                        }
                    }
                    let (status, body, headers) = answer_with_headers(&path);
                    record.lock().unwrap().push((path, auth));
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    if stream.write_all(reply.as_bytes()).is_err() {
                        return;
                    }
                }
            });
        }
    });
    (base, seen)
}

#[test]
fn a_run_becomes_a_chrome_trace_with_its_critical_path() {
    let (base, seen) = serve();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("trace.json");
    let output = support::cigen()
        .args(["trace", "https://github.com/o/r/actions/runs/42", "-o"])
        .arg(&out)
        .env("GITHUB_API_URL", &base)
        .env("GH_TOKEN", "secret-token")
        .env_remove("GITHUB_TOKEN")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let seen = seen.lock().unwrap().clone();
    let paths: Vec<&str> = seen.iter().map(|(path, _)| path.as_str()).collect();
    assert!(
        paths
            .iter()
            .any(|path| path.ends_with("jobs?per_page=100&page=2")),
        "{paths:?}"
    );
    assert!(
        seen.iter()
            .all(|(_, auth)| auth.as_deref() == Some("Bearer secret-token")),
        "{seen:?}"
    );

    let trace: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    let events = trace["traceEvents"].as_array().unwrap();
    let process = events
        .iter()
        .find(|event| event["name"] == "process_name")
        .unwrap();
    assert_eq!(process["args"]["name"], "CI #7 (attempt 2)");
    let spans = |category: &str| {
        events
            .iter()
            .filter(|event| event["cat"] == category)
            .count()
    };
    // Every job of both pages on its own track, and once more for the two on the critical path.
    assert_eq!(spans("job"), 101 + 2);
    assert_eq!(spans("step"), 101 + 2);
    let critical: Vec<&str> = events
        .iter()
        .filter(|event| event["tid"] == 0 && event["cat"] == "job")
        .map(|event| event["name"].as_str().unwrap())
        .collect();
    // The last test shard finished last, and it needs build.
    assert_eq!(critical, ["build", "test (98)"]);
}

#[test]
fn a_missing_workflow_file_still_traces_and_says_why_the_path_is_short() {
    let (base, _) = serve();
    let output = support::cigen()
        .args(["trace", "43", "--repo", "o/r"])
        .env("GITHUB_API_URL", &base)
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("only the job that finished last"),
        "{stderr}"
    );
    let trace: Value = serde_json::from_slice(&output.stdout).unwrap();
    let critical: Vec<&str> = trace["traceEvents"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["tid"] == 0 && event["cat"] == "job")
        .map(|event| event["name"].as_str().unwrap())
        .collect();
    assert_eq!(critical, ["test"]);
}

#[test]
fn an_unknown_run_fails_and_names_the_token() {
    let (base, _) = serve();
    let output = support::cigen()
        .args(["trace", "42", "--repo", "o/other"])
        .env("GITHUB_API_URL", &base)
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .output()
        .unwrap();
    // The stand-in knows only `o/r`: the run itself is a 404, which names the fix.
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("404") && stderr.contains("GH_TOKEN"),
        "{stderr}"
    );
}

#[test]
fn a_token_is_never_sent_to_plain_http_elsewhere() {
    let output = support::cigen()
        .args(["trace", "https://github.com/o/r/actions/runs/42"])
        .env("GITHUB_API_URL", "http://example.invalid")
        .env("GH_TOKEN", "secret-token")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("can't carry the token"), "{stderr}");
}

fn trace_run(base: &str, run: &str) -> std::process::Output {
    support::cigen()
        .args(["trace", run, "--repo", "o/r"])
        .env("GITHUB_API_URL", base)
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .output()
        .unwrap()
}

/// #511's review: pages are read until a short one, whatever `total_count` says; time zero is
/// when the attempt started; a run still going says so.
#[test]
fn every_page_is_read_from_the_attempts_start_and_a_running_run_says_so() {
    let (base, _) = serve();
    let output = trace_run(&base, "44");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("still in progress"), "{stderr}");
    let trace: Value = serde_json::from_slice(&output.stdout).unwrap();
    let events = trace["traceEvents"].as_array().unwrap();
    let jobs: Vec<&Value> = events
        .iter()
        .filter(|event| event["cat"] == "job" && event["tid"] != 0)
        .collect();
    assert_eq!(jobs.len(), 150);
    assert!(
        jobs.iter().all(|job| job["ts"] == 1_000_000),
        "{:?}",
        jobs[0]
    );
    let process = events
        .iter()
        .find(|event| event["name"] == "process_name")
        .unwrap();
    assert_eq!(process["args"]["name"], "CI #8 (in progress)");
}

#[test]
fn fewer_jobs_than_the_api_counts_is_a_warning() {
    let (base, _) = serve();
    let output = trace_run(&base, "45");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("counts 5 jobs") && stderr.contains("listed 2"),
        "{stderr}"
    );
}

#[test]
fn a_redirect_names_where_it_points_and_isnt_followed() {
    let (base, seen) = serve();
    let output = trace_run(&base, "46");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("301")
            && stderr.contains("https://api.example.invalid/repositories/1/actions/runs/46")
            && stderr.contains("doesn't follow redirects"),
        "{stderr}"
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_spent_rate_limit_without_a_token_says_when_it_resets() {
    let (base, _) = serve();
    let output = trace_run(&base, "47");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("60 an hour")
            && stderr.contains("2027-01-15T09:00:00Z")
            && stderr.contains("GH_TOKEN"),
        "{stderr}"
    );
}

#[test]
fn a_malformed_token_is_refused() {
    let output = support::cigen()
        .args(["trace", "42", "--repo", "o/r"])
        .env("GITHUB_API_URL", "http://127.0.0.1:9")
        .env("GH_TOKEN", "two words")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("`GH_TOKEN` is malformed"), "{stderr}");
    assert!(!stderr.contains("two words"), "{stderr}");
}

/// #511's second review: a URL naming an older attempt reads that attempt's own start.
#[test]
fn an_attempt_the_url_names_starts_when_it_started() {
    let (base, seen) = serve();
    let output = support::cigen()
        .args(["trace", "https://github.com/o/r/actions/runs/48/attempts/1"])
        .env("GITHUB_API_URL", &base)
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let trace: Value = serde_json::from_slice(&output.stdout).unwrap();
    let build = trace["traceEvents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["name"] == "build" && event["tid"] != 0)
        .unwrap()
        .clone();
    assert_eq!(build["ts"], 1_000_000, "{build}");
    let paths: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .map(|(path, _)| path.clone())
        .collect();
    assert!(
        !paths.contains(&"/repos/o/r/actions/runs/48".to_string()),
        "{paths:?}"
    );
}
