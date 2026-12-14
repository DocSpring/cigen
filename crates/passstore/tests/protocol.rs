//! The reference store over real HTTP: scopes come from the token, never the body, and only
//! events that run their own ref's code may record.

mod common;

use cigen_passstore::{RECORDING_EVENTS, Repository, Scope};
use common::{
    HASH, KEY, claims, lookup, record, send, send_anonymous, send_authorization, store, token,
};
use serde_json::json;

fn scopes(store: &cigen_passstore::PassStore) -> Vec<Scope> {
    store.passes().into_iter().map(|pass| pass.scope).collect()
}

#[test]
fn a_pull_request_writes_its_own_scope_whatever_its_body_says() {
    let store = store();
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
    assert_eq!(passes[0].scope, Scope::Ref("refs/pull/1/merge".into()));
    assert_eq!(
        passes[0].git_ref, "refs/pull/1/merge",
        "the token's ref, not the body's"
    );
    assert_eq!(passes[0].sha, "abc123");

    assert!(lookup(&store, &main, KEY).is_empty(), "main can't read it");
    assert!(lookup(&store, &other_pr, KEY).is_empty(), "nor can a PR");
    assert_eq!(lookup(&store, &pr, KEY), ["ref"]);

    assert_eq!(record(&store, &main, KEY), 201);
    assert_eq!(lookup(&store, &other_pr, KEY), ["trusted"]);
    assert_eq!(lookup(&store, &pr, KEY), ["ref"], "own scope first");
    // A record is never changed: recording again is a 200.
    assert_eq!(record(&store, &main, KEY), 200);
    assert_eq!(store.passes().len(), 2);
}

#[test]
fn only_events_that_run_their_own_refs_code_may_record() {
    let store = store();
    // On `main`, each of these runs the default branch's workflow on input it doesn't control.
    for event in [
        "pull_request_target",
        "workflow_run",
        "issue_comment",
        "check_run",
        "deployment_status",
        "repository_dispatch",
    ] {
        let untrusted = token(&store, &claims(1, event, "refs/heads/main"), "cigen");
        assert_eq!(record(&store, &untrusted, KEY), 403, "{event}");
        assert!(lookup(&store, &untrusted, KEY).is_empty(), "{event}");
    }
    assert!(store.passes().is_empty());

    // A nightly run on `main` records into main's ref scope; a comment can't plant one there.
    for (n, event) in RECORDING_EVENTS.iter().enumerate() {
        let run = token(&store, &claims(1, event, "refs/heads/main"), "cigen");
        assert_eq!(
            record(&store, &run, &format!("cigen/1/0/job{n}/{HASH}")),
            201
        );
    }
    assert_eq!(
        scopes(&store)
            .iter()
            .filter(|s| **s == Scope::Trusted)
            .count(),
        1,
        "only the push is trusted: {:?}",
        scopes(&store)
    );
}

#[test]
fn repositories_are_kept_apart_and_trust_must_be_configured() {
    let store = store();
    let main = token(&store, &claims(1, "push", "refs/heads/main"), "cigen");
    let other_repo = token(&store, &claims(2, "push", "refs/heads/main"), "cigen");
    assert_eq!(record(&store, &main, KEY), 201);
    assert!(lookup(&store, &other_repo, KEY).is_empty());

    // Repository 2's default branch isn't known, so even its push to main gets a ref scope.
    assert_eq!(record(&store, &other_repo, KEY), 201);
    assert!(
        store
            .passes()
            .iter()
            .any(|pass| pass.repository == Repository::Github(2)
                && pass.scope == Scope::Ref("refs/heads/main".into()))
    );
    let pr = token(
        &store,
        &claims(2, "pull_request", "refs/pull/1/merge"),
        "cigen",
    );
    assert!(lookup(&store, &pr, KEY).is_empty());

    // A push to a branch that isn't trusted gets its own scope; listing it trusts it.
    let release = token(&store, &claims(1, "push", "refs/heads/release"), "cigen");
    assert_eq!(
        record(&store, &release, &format!("cigen/1/0/build1/{HASH}")),
        201
    );
    store.trust_ref(1, "refs/heads/release");
    assert_eq!(
        record(&store, &release, &format!("cigen/1/0/build2/{HASH}")),
        201
    );
    let scopes = scopes(&store);
    assert!(scopes.contains(&Scope::Ref("refs/heads/release".into())));
    assert_eq!(scopes.iter().filter(|s| **s == Scope::Trusted).count(), 2);
}

#[test]
fn a_ref_claim_that_isnt_a_ref_is_refused() {
    let store = store();
    let forged = token(&store, &claims(1, "push", "trusted"), "cigen");
    assert_eq!(record(&store, &forged, KEY), 403);
    let body = json!({ "keys": [KEY] }).to_string();
    assert_eq!(
        send(store.url(), "POST", "/v1/lookup", &forged, &body).0,
        403
    );
    assert!(store.passes().is_empty());
}

#[test]
fn requests_without_a_valid_token_or_body_are_refused() {
    let store = store();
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
    let too_many: Vec<String> = (0..257).map(|n| format!("cigen/1/0/t{n}/{HASH}")).collect();
    let body = json!({ "keys": too_many }).to_string();
    assert_eq!(send(store.url(), "POST", "/v1/lookup", &main, &body).0, 400);
    let body = json!({ "keys": ["cigen/1/0/test"] }).to_string();
    assert_eq!(send(store.url(), "POST", "/v1/lookup", &main, &body).0, 400);
    assert_eq!(record(&store, &main, "not-a-cigen-key"), 400);
    assert_eq!(
        record(&store, &main, &format!("cigen/one/0/test/{HASH}")),
        400
    );
}

/// A fork pull request has no token: naming a public repository, its lookup gets that
/// repository's trusted passes and nothing else; a private repository's, nothing. It can never
/// record.
#[test]
fn a_tokenless_lookup_reads_a_public_repositorys_trusted_passes_only() {
    let store = store();
    let main = token(&store, &claims(1, "push", "refs/heads/main"), "cigen");
    assert_eq!(record(&store, &main, KEY), 201);
    let other = &format!("cigen/1/0/lint/{HASH}");
    let pr = token(
        &store,
        &claims(1, "pull_request", "refs/pull/1/merge"),
        "cigen",
    );
    assert_eq!(record(&store, &pr, other), 201);
    // The same key in the pull request's own scope too.
    assert_eq!(record(&store, &pr, KEY), 201);

    let body = json!({ "keys": [KEY, other], "repository_id": 1 }).to_string();
    let (status, _) = send_anonymous(store.url(), "/v1/lookup", &body);
    assert_eq!(status, 401, "private until set_public");

    store.set_public(1);
    let (status, answer) = send_anonymous(store.url(), "/v1/lookup", &body);
    assert_eq!(status, 200, "{answer}");
    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
    let keys: Vec<&str> = answer["passed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pass| pass["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, [KEY], "trusted passes only, never a pull request's");
    assert_eq!(answer["passed"][0]["scope"], "trusted");

    let (status, _) = send_anonymous(
        store.url(),
        "/v1/lookup",
        &json!({ "keys": [KEY] }).to_string(),
    );
    assert_eq!(status, 401, "a tokenless lookup must name the repository");
    let (status, _) = send_anonymous(
        store.url(),
        "/v1/lookup",
        &json!({ "keys": [KEY], "repository_id": 2 }).to_string(),
    );
    assert_eq!(status, 401, "another repository isn't public");
    // A malformed `Authorization` header isn't "no token": it's refused.
    for malformed in ["Basic abc", "Bearer", "token"] {
        let (status, _) = send_authorization(store.url(), "/v1/lookup", Some(malformed), &body);
        assert_eq!(status, 401, "{malformed}");
    }
    let record_body = json!({ "key": other, "job": "lint", "repository_id": 1 }).to_string();
    assert_eq!(
        send_anonymous(store.url(), "/v1/record", &record_body).0,
        401
    );
}

/// The repository comes from the token: a body naming another repository's id reads nothing of
/// that repository's, even where a tokenless read of it would.
#[test]
fn a_tokens_repository_wins_over_the_body() {
    let store = store();
    store.set_default_branch(2, "main");
    let other = token(&store, &claims(2, "push", "refs/heads/main"), "cigen");
    assert_eq!(record(&store, &other, KEY), 201);
    store.set_public(2);

    let mine = token(&store, &claims(1, "push", "refs/heads/main"), "cigen");
    let body = json!({ "keys": [KEY], "repository_id": 2 }).to_string();
    let (status, answer) = send(store.url(), "POST", "/v1/lookup", &mine, &body);
    assert_eq!(status, 200, "{answer}");
    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(
        answer["passed"],
        json!([]),
        "repository 2's pass leaked to repository 1"
    );
}
