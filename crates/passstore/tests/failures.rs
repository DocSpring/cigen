//! Each mode fails the way a real store does, and the server can't be held open or flooded.

mod common;

use cigen_passstore::{MAX_HEAD, Mode, REQUEST_DEADLINE};
use common::{KEY, claims, record, response, send, store, token};
use serde_json::{Value, json};
use std::io::Write;
use std::net::TcpStream;
use std::time::{Duration, Instant};

#[test]
fn each_mode_fails_the_way_a_real_store_does() {
    let store = store();
    let main = token(&store, &claims(1, "push", "refs/heads/main"), "cigen");
    let lookup = json!({ "keys": [KEY] }).to_string();
    let post = |body: &str, path: &str| send(store.url(), "POST", path, &main, body);

    store.set_mode(Mode::Down);
    assert_eq!(post(&lookup, "/v1/lookup"), (0, String::new()));
    // Tokens come from GitHub, not the store, so they still work.
    token(&store, &claims(1, "push", "refs/heads/main"), "cigen");

    store.set_mode(Mode::Garbage);
    let (status, garbage) = post(&lookup, "/v1/lookup");
    assert_eq!(status, 200);
    assert!(
        serde_json::from_str::<Value>(&garbage).is_err(),
        "{garbage}"
    );

    store.set_mode(Mode::WrongKey);
    let (status, body) = post(&lookup, "/v1/lookup");
    assert_eq!(status, 200);
    let passed: Value = serde_json::from_str(&body).unwrap();
    assert_ne!(passed["passed"][0]["key"], KEY, "{body}");

    store.set_mode(Mode::Error);
    let (status, body) = post(&lookup, "/v1/lookup");
    assert_eq!(status, 500);
    let passed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        passed["passed"][0]["key"], KEY,
        "the 500 looks like a hit: {body}"
    );

    store.set_mode(Mode::Slow(Duration::from_millis(600)));
    let started = Instant::now();
    assert_eq!(post(&lookup, "/v1/lookup").0, 200);
    assert!(started.elapsed() >= Duration::from_millis(600));

    store.set_mode(Mode::OverQuota);
    assert_eq!(record(&store, &main, KEY), 429);
    assert_eq!(post(&lookup, "/v1/lookup").0, 200, "lookups still work");

    store.set_mode(Mode::NotRecorded);
    let record_body = json!({ "key": KEY, "job": "test" }).to_string();
    let (status, body) = post(&record_body, "/v1/record");
    assert_eq!((status, body.as_str()), (200, r#"{"recorded":false}"#));
    assert!(store.passes().is_empty());

    store.set_mode(Mode::Normal);
    assert_eq!(record(&store, &main, KEY), 201);
}

#[test]
fn a_client_trickling_its_request_is_cut_off_at_the_deadline() {
    let store = store();
    let mut stream = TcpStream::connect(store.url().trim_start_matches("http://")).unwrap();
    let started = Instant::now();
    let mut cut_off = false;
    for byte in b"POST /v1/lookup HTTP/1.1\r\nHost: store\r\n"
        .iter()
        .cycle()
    {
        if stream.write_all(&[*byte]).is_err() {
            cut_off = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        if started.elapsed() > REQUEST_DEADLINE * 3 {
            break;
        }
    }
    assert!(cut_off, "still connected after {:?}", started.elapsed());
    assert!(started.elapsed() < REQUEST_DEADLINE * 2);
}

#[test]
fn headers_over_the_cap_are_refused() {
    let store = store();
    let mut stream = TcpStream::connect(store.url().trim_start_matches("http://")).unwrap();
    let padding = "a".repeat(MAX_HEAD as usize);
    // The server may close before reading it all; what matters is that it never answers.
    let _ = write!(
        stream,
        "POST /v1/lookup HTTP/1.1\r\nX-Padding: {padding}\r\nContent-Length: 0\r\n\r\n"
    );
    assert_eq!(response(stream).0, 0);
}
