use super::super::{ReplayChannels, Source};
use super::*;
use std::rc::Rc;
use std::sync::Mutex;

const A: &str = "1111111111111111111111111111111111111111";
const B: &str = "2222222222222222222222222222222222222222";

fn as_of(channels: ReplayChannels) -> Source {
    Source::AsOf {
        date: "2025-01-01".to_string(),
        channels: Rc::new(channels),
    }
}

#[test]
fn keys_name_the_repository_and_ref() {
    assert_eq!(
        key("actions/setup-node@v4").as_deref(),
        Some("actions/setup-node@v4")
    );
    // A path inside the repository resolves with the repository.
    assert_eq!(
        key("github/codeql-action/init@main").as_deref(),
        Some("github/codeql-action@main")
    );
    // A short SHA is a ref name to the server: it matches nothing, so the job runs.
    assert_eq!(
        key("actions/checkout@1111111").as_deref(),
        Some("actions/checkout@1111111")
    );
    assert_eq!(key(&format!("actions/checkout@{A}")), None);
    assert_eq!(key("actions/checkout"), None);
    assert_eq!(key("checkout@v4"), None);
    assert!(is_commit(A) && is_commit(&A.to_uppercase()));
    assert!(!is_commit(&A[1..]) && !is_commit(&format!("{}g", &A[1..])));
}

/// A full commit is exact: it resolves to itself with no request, from every source.
#[test]
fn a_full_commit_makes_no_request() {
    let sent = requests();
    let key = format!("actions/checkout@{A}");
    for source in [Source::Live, as_of(ReplayChannels::default())] {
        let resolution = resolve(&key, &source);
        assert_eq!(resolution.value, A);
        assert_eq!(
            resolution.described,
            format!("action `{key}`, pinned to a commit")
        );
    }
    assert_eq!(requests(), sent);
}

/// A planned job hashes the commit its plan resolved, without asking a server, and reports it
/// for the plan's hand-off.
#[test]
fn a_planned_ref_hashes_the_plans_commit() {
    take_resolved_action_refs();
    let sent = requests();
    let planned = BTreeMap::from([("actions/setup-node@v4".to_string(), A.to_string())]);
    let resolution =
        with_planned_action_refs(planned, || resolve("actions/setup-node@v4", &Source::Live));
    assert_eq!(resolution.value, A);
    assert_eq!(requests(), sent);
    assert_eq!(
        take_resolved_action_refs(),
        BTreeMap::from([("actions/setup-node@v4".to_string(), A.to_string())])
    );
    assert!(take_resolved_action_refs().is_empty());
}

/// Replay can't know where a ref pointed: each hash is used once, never a constant, unless
/// tags are assumed fixed.
#[test]
fn replay_hashes_an_unresolved_ref_once() {
    let source = as_of(ReplayChannels::default());
    let first = resolve("actions/setup-node@v4", &source);
    let second = resolve("actions/setup-node@v4", &source);
    assert!(first.value.starts_with("unresolved "), "{first:?}");
    assert_ne!(first.value, second.value);
    let fixed = as_of(ReplayChannels::assuming_fixed_images());
    assert_eq!(
        resolve("actions/setup-node@v4", &fixed).value,
        resolve("actions/setup-node@v4", &fixed).value
    );
}

#[test]
fn the_stand_in_names_each_refs_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refs.json");
    std::fs::write(&path, format!(r#"{{"a/b@v1": "{A}", "*": "{B}"}}"#)).unwrap();
    let url = format!("file://{}", path.display());
    assert_eq!(from_stand_in(&url, "a/b@v1").unwrap(), A);
    assert_eq!(from_stand_in(&url, "c/d@v2").unwrap(), B);
    std::fs::write(&path, format!(r#"{{"a/b@v1": "{A}"}}"#)).unwrap();
    assert!(from_stand_in(&url, "c/d@v2").is_err());
    assert!(from_stand_in(path.to_str().unwrap(), "a/b@v1").is_err());
}

/// A server on 127.0.0.1 that answers every request with `status` and `body`, and keeps each
/// request's `Authorization` header (empty when there was none).
fn server(status: u16, body: Vec<u8>) -> (String, std::sync::Arc<Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut length, mut auth) = (0, String::new());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    auth = line.trim().to_string();
                }
            }
            let mut request = vec![0; length];
            let _ = reader.read_exact(&mut request);
            kept.lock().unwrap().push(auth);
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    (url, seen)
}

fn refs(lines: &[String]) -> Vec<u8> {
    let mut body: Vec<u8> = lines
        .iter()
        .flat_map(|line| {
            let text = format!("{line}\n");
            let mut packet = format!("{:04x}", text.len() + 4).into_bytes();
            packet.extend_from_slice(text.as_bytes());
            packet
        })
        .collect();
    body.extend_from_slice(b"0000");
    body
}

/// An Enterprise Server that refuses (401, as one in private mode does) is never passed over
/// for github.com: the runner would run the server's own copy.
#[test]
fn a_refusing_server_doesnt_fall_back_to_github() {
    let (own, _) = server(401, Vec::new());
    let (github, asked) = server(200, refs(&[format!("{A} refs/tags/v4")]));
    let result = ask_servers(&[&own, &github], None, "actions/checkout", "v4");
    assert!(result.is_err(), "{result:?}");
    assert!(asked.lock().unwrap().is_empty(), "github.com was asked");
}

/// A server with no such repository, asked without a token, passes the ref to github.com.
#[test]
fn a_missing_repository_falls_back_to_github() {
    let (own, own_seen) = server(404, Vec::new());
    let (github, github_seen) = server(200, refs(&[format!("{A} refs/tags/v4")]));
    let result = ask_servers(&[&own, &github], None, "actions/checkout", "v4");
    assert_eq!(result.as_deref(), Ok(A));
    assert_eq!(own_seen.lock().unwrap().as_slice(), [String::new()]);
    assert_eq!(github_seen.lock().unwrap().as_slice(), [String::new()]);
}

/// A server that got the token and answers 404 may hold a private copy the token can't read,
/// which the runner would use: the ref is unresolved, and github.com isn't asked.
#[test]
fn a_missing_repository_with_the_token_is_final() {
    let (own, own_seen) = server(404, Vec::new());
    let (github, github_seen) = server(200, refs(&[format!("{A} refs/tags/v4")]));
    let result = ask_servers(
        &[&own, &github],
        Some("secret".to_string()),
        "actions/checkout",
        "v4",
    );
    let error = result.unwrap_err();
    assert!(error.contains("CIGEN_ACTIONS_TOKEN can read"), "{error}");
    let own_auth = own_seen.lock().unwrap()[0].to_ascii_lowercase();
    assert!(own_auth.starts_with("authorization: basic"), "{own_auth}");
    assert!(github_seen.lock().unwrap().is_empty());
}

/// A server that has the repository but not the ref is final, as the runner would use it.
#[test]
fn a_missing_ref_on_the_own_server_is_final() {
    let (own, _) = server(200, refs(&[]));
    let (github, asked) = server(200, refs(&[format!("{A} refs/tags/v4")]));
    assert!(ask_servers(&[&own, &github], None, "a/b", "v4").is_err());
    assert!(asked.lock().unwrap().is_empty());
}

/// An answer over the cap is an error, not a process that fills the memory.
#[test]
fn an_oversized_answer_is_refused() {
    let line = format!("{A} refs/tags/v4");
    let (own, _) = server(200, refs(&vec![line; 30_000]));
    let error = ask_servers(&[&own], None, "a/b", "v4").unwrap_err();
    assert!(error.contains("at most"), "{error}");
}
