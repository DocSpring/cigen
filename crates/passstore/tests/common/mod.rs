//! Raw HTTP helpers for the store's tests, so the tests see exactly what a client would.

#![allow(dead_code)]

use cigen_mockci::{OidcClaims, OidcGrant, OidcProvider};
use cigen_passstore::PassStore;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// A key's hash part: 64 lowercase hex characters, as `cigen hash` prints.
pub const HASH: &str = "9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";
pub const KEY: &str =
    "cigen/1/0/test/9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";

/// Sends one request and returns the status (0 if the connection closed with no answer) and
/// the body.
pub fn send(url: &str, method: &str, path: &str, token: &str, body: &str) -> (u16, String) {
    let address = url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    response(stream)
}

/// Sends a POST with no `Authorization` header, as a fork pull request's job would: the status
/// and the body.
pub fn send_anonymous(url: &str, path: &str, body: &str) -> (u16, String) {
    send_authorization(url, path, None, body)
}

/// Sends a POST with this `Authorization` header value, or none.
pub fn send_authorization(
    url: &str,
    path: &str,
    authorization: Option<&str>,
    body: &str,
) -> (u16, String) {
    let address = url.trim_start_matches("http://");
    let mut stream = TcpStream::connect(address).unwrap();
    let header = authorization
        .map(|value| format!("Authorization: {value}\r\n"))
        .unwrap_or_default();
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {address}\r\n{header}Content-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    response(stream)
}

/// Reads a whole response: its status (0 if none) and body.
pub fn response(mut stream: TcpStream) -> (u16, String) {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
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

/// A store whose repository 1 has `main` as its default branch.
pub fn store() -> PassStore {
    let store = PassStore::start().unwrap();
    store.set_default_branch(1, "main");
    store
}

pub fn claims(repository_id: u64, event: &str, git_ref: &str) -> OidcClaims {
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

/// Trades a job's grant for an ID token, the way a job does: the status and the token.
pub fn mint(store: &PassStore, grant: &OidcGrant, audience: &str) -> (u16, String) {
    let path = grant.request_url.trim_start_matches(store.url());
    let (status, body) = send(
        store.url(),
        "GET",
        &format!("{path}&audience={audience}"),
        &grant.request_token,
        "",
    );
    let token = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|value| value["value"].as_str().map(String::from))
        .unwrap_or_default();
    (status, token)
}

/// A live token for these claims.
pub fn token(store: &PassStore, claims: &OidcClaims, audience: &str) -> String {
    let (status, token) = mint(store, &store.oidc().grant(claims), audience);
    assert_eq!(status, 200);
    token
}

/// Records `key` with a body that lies about its ref and commit: the status.
pub fn record(store: &PassStore, token: &str, key: &str) -> u16 {
    let body = json!({ "key": key, "job": "test", "sha": "forged", "ref": "refs/heads/main" });
    send(store.url(), "POST", "/v1/record", token, &body.to_string()).0
}

/// The scopes (`trusted` or `ref`) of the passes a lookup of `key` returns.
pub fn lookup(store: &PassStore, token: &str, key: &str) -> Vec<String> {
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
