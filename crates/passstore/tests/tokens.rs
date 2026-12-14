//! Token requests and ID tokens can't be guessed, and stop working when their job ends.

mod common;

use cigen_mockci::OidcProvider;
use common::{KEY, claims, mint, record, store};

#[test]
fn grants_and_tokens_cant_be_guessed() {
    let store = store();
    let first = store.oidc().grant(&claims(1, "push", "refs/heads/main"));
    let second = store
        .oidc()
        .grant(&claims(1, "pull_request", "refs/pull/1/merge"));
    for grant in [&first, &second] {
        assert!(!grant.request_url.contains("grant-1"), "{grant:?}");
        assert_eq!(grant.request_token.len(), 32, "{grant:?}");
    }
    assert_ne!(first.request_token, second.request_token);

    // A pull request job can't use main's grant with its own request token.
    let mut stolen = first.clone();
    stolen.request_token = second.request_token.clone();
    assert_eq!(mint(&store, &stolen, "cigen").0, 401);

    let (status, token) = mint(&store, &first, "cigen");
    assert_eq!(status, 200);
    assert_eq!(token.len(), 32);
    assert_ne!(token, mint(&store, &first, "cigen").1, "each token is new");
}

#[test]
fn a_jobs_grant_and_its_tokens_end_with_the_job() {
    let store = store();
    let oidc = store.oidc();
    let grant = oidc.grant(&claims(1, "push", "refs/heads/main"));
    let (_, token) = mint(&store, &grant, "cigen");
    assert_eq!(record(&store, &token, KEY), 201);

    oidc.revoke(&grant);
    assert_eq!(mint(&store, &grant, "cigen").0, 404, "the grant has ended");
    assert_eq!(
        record(&store, &token, &KEY.replace("test", "build")),
        401,
        "so has the token"
    );
}
