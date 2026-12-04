//! The reference store over real HTTP: scopes come from the token, never the body, and each
//! failure mode fails the way a real store would.

use cigen_mockci::{OidcClaims, OidcProvider};
use cigen_passstore::{Mode, PassStore};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// Sends one request and returns the status (0 if the connection closed with no answer) and
/// the body.
fn send(url: &str, method: &str, path_and_query: &str, token: &str, body: &str) -> (u16, String) {
    let address = url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "{method} {path_and_query} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    (status, body)
}

fn claims(repository_id: u64, event: &str, git_ref: &str) -> OidcClaims {
    OidcClaims {
        repository: "mockci/repo".into(),
        repository_id,
        repository_owner_id: 7,
        git_ref: git_ref.into(),
        event_name: event.into(),
        sha: "abc123".into(),
        job_workflow_ref: format!("mockci/repo/.github/workflows/ci.yml@{git_ref}"),
        run_id: 1,
        run_attempt: 1,
    }
}

/// A token for these claims, fetched the way a job fetches one.
fn token(store: &PassStore, claims: &OidcClaims, audience: &str) -> String {
    let grant = store.oidc().grant(claims);
    let path = grant
        .request_url
        .trim_start_matches(store.url())
        .to_string();
    let (status, body) = send(
        store.url(),
        "GET",
        &format!("{path}&audience={audience}"),
        &grant.request_token,
        "",
    );
    assert_eq!(status, 200, "{body}");
    let value: Value = serde_json::from_str(&body).unwrap();
    value["value"].as_str().unwrap().to_string()
}

fn record(store: &PassStore, token: &str, key: &str) -> u16 {
    let body = json!({ "key": key, "job": "test", "sha": "forged", "ref": "refs/heads/main" });
    send(store.url(), "POST", "/v1/record", token, &body.to_string()).0
}

/// The scopes (`trusted` or `ref`) of the passes a lookup of `key` returns.
fn lookup(store: &PassStore, token: &str, key: &str) -> Vec<String> {
    let body = json!({ "keys": [key] }).to_string();
    let (status, body) = send(store.url(), "POST", "/v1/lookup", token, &body);
    assert_eq!(status, 200, "{body}");
    let value: Value = serde_json::from_str(&body).unwrap();
    value["passed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pass| pass["scope"].as_str().unwrap().to_string())
        .collect()
}

const KEY: &str = "cigen/1/0/test/9f2c";

#[test]
fn a_pull_request_writes_its_own_scope_whatever_its_body_says() {
    let store = PassStore::start().unwrap();
    let pr = token(
        &store,
        &claims(1, "pull_request", "refs/pull/1/merge"),
        "cigen",
    );
    let main = token(&store, &claims(1, "push", "refs/heads/main"), "cigen");
    let other_pr = token(
        &store,
        &claims(1, "pull_request", "refs/pull/2/merge"),
        "cigen",
    );

    assert_eq!(record(&store, &pr, KEY), 201);
    let passes = store.passes();
    assert_eq!(passes[0].scope, "refs/pull/1/merge", "{passes:?}");
    assert_eq!(
        passes[0].git_ref, "refs/pull/1/merge",
        "the token's ref, not the body's"
    );
    assert_eq!(passes[0].sha, "abc123");

    assert!(
        lookup(&store, &main, KEY).is_empty(),
        "main can't read a PR's pass"
    );
    assert!(
        lookup(&store, &other_pr, KEY).is_empty(),
        "nor can another PR"
    );
    assert_eq!(lookup(&store, &pr, KEY), ["ref"]);

    assert_eq!(record(&store, &main, KEY), 201);
    assert_eq!(
        lookup(&store, &other_pr, KEY),
        ["trusted"],
        "PRs read main's passes"
    );
    assert_eq!(lookup(&store, &pr, KEY), ["ref"], "own scope first");
    // A record is never changed: recording again is a 200.
    assert_eq!(record(&store, &main, KEY), 200);
    assert_eq!(store.passes().len(), 2);
}

#[test]
fn repositories_and_untrusted_triggers_are_kept_apart() {
    let store = PassStore::start().unwrap();
    let main = token(&store, &claims(1, "push", "refs/heads/main"), "cigen");
    let other_repo = token(&store, &claims(2, "push", "refs/heads/main"), "cigen");
    assert_eq!(record(&store, &main, KEY), 201);
    assert!(lookup(&store, &other_repo, KEY).is_empty());

    let target = token(
        &store,
        &claims(1, "pull_request_target", "refs/heads/main"),
        "cigen",
    );
    assert_eq!(record(&store, &target, KEY), 403);
    assert_eq!(
        lookup(&store, &target, KEY),
        ["trusted"],
        "it may still look up"
    );

    // A push to a branch that isn't trusted gets its own scope; listing it trusts it.
    let release = claims(1, "push", "refs/heads/release");
    let release_token = token(&store, &release, "cigen");
    assert_eq!(record(&store, &release_token, "cigen/1/0/build/1"), 201);
    store.trust_ref(1, "refs/heads/release");
    assert_eq!(record(&store, &release_token, "cigen/1/0/build/2"), 201);
    let scopes: Vec<String> = store.passes().iter().map(|p| p.scope.clone()).collect();
    assert!(
        scopes.contains(&"refs/heads/release".to_string()),
        "{scopes:?}"
    );
    assert_eq!(
        scopes.iter().filter(|s| *s == "trusted").count(),
        2,
        "{scopes:?}"
    );
}

#[test]
fn requests_without_a_valid_token_or_body_are_refused() {
    let store = PassStore::start().unwrap();
    let body = json!({ "keys": [KEY] }).to_string();
    assert_eq!(
        send(store.url(), "POST", "/v1/lookup", "made-up", &body).0,
        401
    );
    let wrong_audience = token(
        &store,
        &claims(1, "push", "refs/heads/main"),
        "sts.amazonaws.com",
    );
    assert_eq!(
        send(store.url(), "POST", "/v1/lookup", &wrong_audience, &body).0,
        401
    );

    let main = token(&store, &claims(1, "push", "refs/heads/main"), "cigen");
    assert_eq!(
        send(store.url(), "POST", "/v1/lookup", &main, "not json").0,
        400
    );
    let too_many: Vec<String> = (0..257).map(|n| format!("cigen/1/0/t/{n}")).collect();
    let body = json!({ "keys": too_many }).to_string();
    assert_eq!(send(store.url(), "POST", "/v1/lookup", &main, &body).0, 400);
    assert_eq!(record(&store, &main, "not-a-cigen-key"), 400);
}

#[test]
fn each_mode_fails_the_way_a_real_store_does() {
    let store = PassStore::start().unwrap();
    let main = token(&store, &claims(1, "push", "refs/heads/main"), "cigen");
    let body = json!({ "keys": [KEY] }).to_string();

    store.set_mode(Mode::Down);
    assert_eq!(
        send(store.url(), "POST", "/v1/lookup", &main, &body),
        (0, String::new())
    );
    // Tokens come from GitHub, not the store, so they still work.
    token(&store, &claims(1, "push", "refs/heads/main"), "cigen");

    store.set_mode(Mode::Garbage);
    let (status, garbage) = send(store.url(), "POST", "/v1/lookup", &main, &body);
    assert_eq!(status, 200);
    assert!(
        serde_json::from_str::<Value>(&garbage).is_err(),
        "{garbage}"
    );

    store.set_mode(Mode::Error);
    assert_eq!(send(store.url(), "POST", "/v1/lookup", &main, &body).0, 500);

    store.set_mode(Mode::Slow(Duration::from_millis(600)));
    let started = Instant::now();
    assert_eq!(send(store.url(), "POST", "/v1/lookup", &main, &body).0, 200);
    assert!(started.elapsed() >= Duration::from_millis(600));

    store.set_mode(Mode::Normal);
    assert_eq!(record(&store, &main, KEY), 201);
}
