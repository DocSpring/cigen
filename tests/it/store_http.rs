//! cigen's HTTP pass-record client (`cigen::store::HttpStore`) against the reference store
//! (`crates/passstore`). Every way the store can fail makes a lookup an error, which the planner
//! reads as "no passes", so the job runs; a record that fails is an error and changes nothing.

use cigen::store::{
    Auth, HttpStore, PassKey, PassRecord, PassStore as _, Recorded, RunIdentity, request_oidc_token,
};
use cigen_mockci::{OidcClaims, OidcProvider};
use cigen_passstore::{Mode, PassStore, Scope};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const REPOSITORY: u64 = 1;

fn store() -> PassStore {
    let store = PassStore::start().unwrap();
    store.set_default_branch(REPOSITORY, "main");
    store
}

fn claims(event: &str, git_ref: &str) -> OidcClaims {
    OidcClaims {
        repository: "mockci/repo".into(),
        repository_id: REPOSITORY,
        repository_owner_id: 7,
        git_ref: git_ref.into(),
        event_name: event.into(),
        sha: "abc123".into(),
        job_workflow_ref: format!("mockci/repo/.github/workflows/ci.yml@{git_ref}"),
        run_id: 1,
        run_attempt: 1,
    }
}

fn run(event: &str, git_ref: &str) -> RunIdentity {
    RunIdentity {
        event: event.into(),
        git_ref: git_ref.into(),
        sha: "abc123".into(),
        run_url: "https://example.test/run/1".into(),
        run_attempt: 1,
        cigen_version: "0.0.0".into(),
    }
}

/// A client holding a token for a run with this event and ref, minted the way a job gets one.
fn client(store: &PassStore, event: &str, git_ref: &str) -> HttpStore {
    let grant = store.oidc().grant(&claims(event, git_ref));
    let token = request_oidc_token(
        &grant.request_url,
        &grant.request_token,
        Duration::from_secs(5),
    )
    .unwrap();
    HttpStore::new(store.url(), Auth::Token(token))
}

const HASH: &str = "9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";

fn key(job: &str) -> PassKey {
    PassKey::new(1, 0, job, HASH).unwrap()
}

fn record(job: &str) -> PassRecord {
    PassRecord {
        job: job.into(),
        ..PassRecord::default()
    }
}

const MAIN: &str = "refs/heads/main";
const PR: &str = "refs/pull/1/merge";

/// `main` records `test`; a lookup for `test` and `lint` finds `test` only.
fn main_with_a_pass(store: &PassStore) {
    let main = client(store, "push", MAIN);
    assert_eq!(
        main.record(&run("push", MAIN), &key("test"), &record("test"))
            .unwrap(),
        Recorded::Yes
    );
}

#[test]
fn a_pass_main_recorded_is_found_by_main_and_pull_requests() {
    let store = store();
    main_with_a_pass(&store);
    for (event, git_ref) in [("push", MAIN), ("pull_request", PR)] {
        let found = client(&store, event, git_ref)
            .lookup(&run(event, git_ref), &[key("test"), key("lint")])
            .unwrap();
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            [&key("test")],
            "{git_ref}"
        );
        let pass = &found[&key("test")];
        assert_eq!(
            (pass.scope.as_str(), pass.git_ref.as_str()),
            ("trusted", MAIN)
        );
        assert_eq!(pass.run_url, "https://example.test/run/1");
    }
}

#[test]
fn a_pull_requests_pass_is_its_own_and_never_mains() {
    let store = store();
    let pr = client(&store, "pull_request", PR);
    pr.record(&run("pull_request", PR), &key("test"), &record("test"))
        .unwrap();
    assert!(
        pr.lookup(&run("pull_request", PR), &[key("test")])
            .unwrap()
            .contains_key(&key("test"))
    );
    let main = client(&store, "push", MAIN);
    assert!(
        main.lookup(&run("push", MAIN), &[key("test")])
            .unwrap()
            .is_empty()
    );
    // The record's body claimed nothing about scope: the store took it from the token.
    assert_eq!(store.passes()[0].scope, Scope::Ref(PR.into()));
}

#[test]
fn untrusted_events_never_record() {
    let store = store();
    for event in ["pull_request_target", "issue_comment", "workflow_run", ""] {
        let main = client(&store, event, MAIN);
        let error = main
            .record(&run(event, MAIN), &key("test"), &record("test"))
            .unwrap_err();
        assert!(format!("{error:#}").contains("doesn't record"), "{error:#}");
        // They may still look up.
        assert!(
            main.lookup(&run(event, MAIN), &[key("test")]).is_ok(),
            "{event}"
        );
    }
    assert!(store.passes().is_empty());
}

#[test]
fn a_run_without_a_token_never_records_and_finds_nothing_in_a_private_store() {
    let store = store();
    main_with_a_pass(&store);
    let fork = HttpStore::new(
        store.url(),
        Auth::Anonymous {
            repository_id: REPOSITORY,
        },
    );
    assert!(
        fork.record(&run("pull_request", PR), &key("lint"), &record("lint"))
            .is_err()
    );
    // The reference store has no tokenless read yet: a refused lookup is an error, a miss.
    assert!(
        fork.lookup(&run("pull_request", PR), &[key("test")])
            .is_err()
    );
    assert_eq!(store.passes().len(), 1);
}

#[test]
fn every_way_the_store_fails_makes_a_lookup_an_error() {
    let store = store();
    main_with_a_pass(&store);
    let main = client(&store, "push", MAIN)
        .with_timeouts(Duration::from_millis(500), Duration::from_secs(2));
    for mode in [
        Mode::Down,
        Mode::Slow(Duration::from_secs(2)),
        Mode::Garbage,
        Mode::WrongKey,
        Mode::Error,
    ] {
        store.set_mode(mode);
        let start = Instant::now();
        let result = main.lookup(&run("push", MAIN), &[key("test")]);
        assert!(result.is_err(), "{mode:?}: {result:?}");
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "{mode:?} took {:?}",
            start.elapsed()
        );
    }
    // Quota modes refuse records, not lookups.
    for mode in [Mode::OverQuota, Mode::NotRecorded, Mode::Normal] {
        store.set_mode(mode);
        assert!(
            main.lookup(&run("push", MAIN), &[key("test")])
                .unwrap()
                .contains_key(&key("test")),
            "{mode:?}"
        );
    }
}

#[test]
fn every_way_a_record_fails_is_an_error_and_a_full_store_says_no() {
    let store = store();
    let main = client(&store, "push", MAIN)
        .with_timeouts(Duration::from_millis(500), Duration::from_secs(2));
    for mode in [Mode::Down, Mode::Garbage, Mode::Error] {
        store.set_mode(mode);
        let result = main.record(&run("push", MAIN), &key("test"), &record("test"));
        assert!(result.is_err(), "{mode:?}: {result:?}");
    }
    for mode in [Mode::OverQuota, Mode::NotRecorded] {
        store.set_mode(mode);
        let result = main
            .record(&run("push", MAIN), &key("test"), &record("test"))
            .unwrap();
        assert!(matches!(result, Recorded::No(_)), "{mode:?}: {result:?}");
    }
    assert!(store.passes().is_empty(), "{:?}", store.passes());
    // A store that answers too late is an error too, though it may still record: the run did
    // pass, so that pass is true.
    store.set_mode(Mode::Slow(Duration::from_secs(2)));
    let start = Instant::now();
    assert!(
        main.record(&run("push", MAIN), &key("test"), &record("test"))
            .is_err()
    );
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn a_lookup_of_many_keys_goes_in_batches_and_keeps_to_its_deadline() {
    let store = store();
    main_with_a_pass(&store);
    let main = client(&store, "push", MAIN);
    let mut keys: Vec<PassKey> = (0..600).map(|n| key(&format!("job{n}"))).collect();
    keys.push(key("test"));
    keys.push(key("test"));
    let found = main.lookup(&run("push", MAIN), &keys).unwrap();
    assert_eq!(found.keys().collect::<Vec<_>>(), [&key("test")]);

    // Three batches of 0.4 s each don't fit in a 1 s deadline: the whole lookup is a miss.
    store.set_mode(Mode::Slow(Duration::from_millis(400)));
    let slow =
        client(&store, "push", MAIN).with_timeouts(Duration::from_secs(2), Duration::from_secs(1));
    let start = Instant::now();
    assert!(slow.lookup(&run("push", MAIN), &keys).is_err());
    assert!(
        start.elapsed() < Duration::from_millis(1500),
        "{:?}",
        start.elapsed()
    );
}

/// A server that answers every request with `response` (the status line on), counting them.
struct Fake {
    url: String,
    requests: Arc<AtomicUsize>,
}

fn fake(response: String) -> Fake {
    fake_at("127.0.0.1", response)
}

/// A fake store listening on `address` (`127.0.0.2` is this machine too, on Linux).
fn fake_at(address: &str, response: String) -> Fake {
    let listener = TcpListener::bind(format!("{address}:0")).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let mut buffer = [0u8; 65536];
            let _ = stream.read(&mut buffer);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    Fake { url, requests }
}

fn json_response(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A lookup answer with these passes for `key("test")`.
fn passes(entries: &[&str]) -> String {
    let passed: Vec<String> = entries
        .iter()
        .map(|entry| entry.replace("KEY", key("test").as_str()))
        .collect();
    json_response("200 OK", &format!("{{\"passed\": [{}]}}", passed.join(",")))
}

const GOOD: &str = r#"{"key": "KEY", "scope": "trusted", "sha": "abc", "ref": "refs/heads/main"}"#;

fn token_store(url: &str) -> HttpStore {
    HttpStore::new(url, Auth::Token("secret-token-value".into()))
}

#[test]
fn a_redirect_is_never_followed() {
    let claims_a_pass = fake(passes(&[GOOD]));
    assert!(
        token_store(&claims_a_pass.url)
            .lookup(&run("push", MAIN), &[key("test")])
            .is_ok()
    );
    let redirect = fake(format!(
        "HTTP/1.1 302 Found\r\nLocation: {}/v1/lookup\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        claims_a_pass.url
    ));
    let before = claims_a_pass.requests.load(Ordering::SeqCst);
    let result = token_store(&redirect.url).lookup(&run("push", MAIN), &[key("test")]);
    assert!(result.is_err(), "{result:?}");
    assert_eq!(claims_a_pass.requests.load(Ordering::SeqCst), before);
}

#[test]
fn a_lookup_answer_that_breaks_the_protocol_is_a_miss() {
    for (case, entries) in [
        (
            "another scope",
            vec![r#"{"key": "KEY", "scope": "everyone", "sha": "abc", "ref": "refs/heads/main"}"#],
        ),
        ("the same key twice", vec![GOOD, GOOD]),
        (
            "no sha",
            vec![r#"{"key": "KEY", "scope": "trusted", "ref": "refs/heads/main"}"#],
        ),
        (
            "a sha that isn't a string",
            vec![r#"{"key": "KEY", "scope": "trusted", "sha": 1, "ref": "refs/heads/main"}"#],
        ),
        (
            "no ref",
            vec![r#"{"key": "KEY", "scope": "trusted", "sha": "abc"}"#],
        ),
    ] {
        let server = fake(passes(&entries));
        let result = token_store(&server.url).lookup(&run("push", MAIN), &[key("test")]);
        assert!(result.is_err(), "{case}: {result:?}");
    }
}

#[test]
fn recorded_must_be_true_or_false() {
    for (body, expected) in [
        (r#"{"recorded": true}"#, Some(Recorded::Yes)),
        ("", Some(Recorded::Yes)),
        (r#"{"recorded": "false"}"#, None),
        (r#"{"recorded": 0}"#, None),
        // No `recorded` means it was kept; a body that isn't an object is no answer.
        ("{}", Some(Recorded::Yes)),
        (r#"{"recorded": null}"#, None),
        ("[]", None),
        ("123", None),
    ] {
        let server = fake(json_response("201 Created", body));
        let result =
            token_store(&server.url).record(&run("push", MAIN), &key("test"), &record("test"));
        assert_eq!(result.ok(), expected, "{body}");
    }
}

#[test]
fn some_requests_never_reach_the_store() {
    let server = fake(passes(&[GOOD]));
    // A tokenless run doesn't record.
    let fork = HttpStore::new(
        &server.url,
        Auth::Anonymous {
            repository_id: REPOSITORY,
        },
    );
    assert!(
        fork.record(&run("pull_request", PR), &key("test"), &record("test"))
            .is_err()
    );
    // A lookup out of time doesn't start.
    let late = token_store(&server.url).with_timeouts(Duration::from_secs(2), Duration::ZERO);
    let error = late.lookup(&run("push", MAIN), &[key("test")]).unwrap_err();
    assert!(format!("{error:#}").contains("deadline"), "{error:#}");
    // A token doesn't go over plain HTTP to another machine.
    let remote = token_store("http://store.example.invalid");
    let error = remote
        .lookup(&run("push", MAIN), &[key("test")])
        .unwrap_err();
    assert!(format!("{error:#}").contains("can't carry"), "{error:#}");
    assert_eq!(server.requests.load(Ordering::SeqCst), 0);
}

#[test]
fn debug_output_never_shows_the_token() {
    let store = token_store("https://store.example");
    let printed = format!("{store:?}");
    assert!(!printed.contains("secret-token-value"), "{printed}");
    assert!(printed.contains("redacted"), "{printed}");
}

/// `http://localhost@host` is a request to `host`: no token goes over plain HTTP to a URL that
/// names this machine only in its user info.
#[test]
fn a_url_that_only_names_this_machine_in_its_user_info_gets_no_token() {
    let elsewhere = fake_at("127.0.0.2", passes(&[GOOD]));
    let port = elsewhere.url.rsplit(':').next().unwrap();
    for userinfo in [
        "localhost",
        "localhost:pw",
        "localhost:80",
        "127.0.0.1:x",
        "[::1]",
        "[::1]:x",
    ] {
        let url = format!("http://{userinfo}@127.0.0.2:{port}");
        let error = token_store(&url)
            .lookup(&run("push", MAIN), &[key("test")])
            .unwrap_err();
        assert!(
            format!("{error:#}").contains("can't carry"),
            "{url}: {error:#}"
        );
        // Not even over HTTPS: user info in a store's URL is never right.
        let https = format!("https://{userinfo}@store.example");
        let error = token_store(&https)
            .lookup(&run("push", MAIN), &[key("test")])
            .unwrap_err();
        assert!(
            format!("{error:#}").contains("can't carry"),
            "{https}: {error:#}"
        );
    }
    assert_eq!(elsewhere.requests.load(Ordering::SeqCst), 0);
    // The same machine, named properly, gets it.
    for host in ["localhost", "127.0.0.1"] {
        let local = fake(passes(&[GOOD]));
        let url = local.url.replace("127.0.0.1", host);
        let found = token_store(&url)
            .lookup(&run("push", MAIN), &[key("test")])
            .unwrap();
        assert_eq!(found.len(), 1, "{url}");
    }
}

/// A tokenless (fork) lookup reads trusted passes only: a `ref` pass the store sends anyway is
/// a miss.
#[test]
fn a_tokenless_lookup_ignores_a_ref_pass() {
    let server = fake(passes(&[
        r#"{"key": "KEY", "scope": "ref", "sha": "abc", "ref": "refs/pull/1/merge"}"#,
    ]));
    let fork = HttpStore::new(
        &server.url,
        Auth::Anonymous {
            repository_id: REPOSITORY,
        },
    );
    assert!(
        fork.lookup(&run("pull_request", PR), &[key("test")])
            .unwrap()
            .is_empty()
    );
    let server = fake(passes(&[GOOD]));
    let fork = HttpStore::new(
        &server.url,
        Auth::Anonymous {
            repository_id: REPOSITORY,
        },
    );
    assert_eq!(
        fork.lookup(&run("pull_request", PR), &[key("test")])
            .unwrap()
            .len(),
        1
    );
}
