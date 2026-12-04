//! cigen's HTTP pass-record client (`cigen::store::HttpStore`) against the reference store
//! (`crates/passstore`). Every way the store can fail makes a lookup an error, which the planner
//! reads as "no passes", so the job runs; a record that fails is an error and changes nothing.

use cigen::store::{
    Auth, HttpStore, PassKey, PassRecord, PassStore as _, RunIdentity, request_oidc_token,
};
use cigen_mockci::{OidcClaims, OidcProvider};
use cigen_passstore::{Mode, PassStore, Scope};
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

fn key(job: &str) -> PassKey {
    PassKey::new(1, 0, job, "9f2c").unwrap()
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
    main.record(&run("push", MAIN), &key("test"), &record("test"))
        .unwrap();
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
fn every_way_a_record_fails_is_an_error_and_records_nothing() {
    let store = store();
    let main = client(&store, "push", MAIN)
        .with_timeouts(Duration::from_millis(500), Duration::from_secs(2));
    for mode in [
        Mode::Down,
        Mode::Garbage,
        Mode::Error,
        Mode::OverQuota,
        Mode::NotRecorded,
    ] {
        store.set_mode(mode);
        let result = main.record(&run("push", MAIN), &key("test"), &record("test"));
        assert!(result.is_err(), "{mode:?}");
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
