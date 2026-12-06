//! CircleCI's V3 tokens: a pass is trusted only when the job's checkout and its config both come
//! from the project's default branch, so a branch can't pass for `main` by checking `main` out
//! under its own config.

mod common;

use cigen_mockci::{CircleciOidcClaims, OidcProvider};
use cigen_passstore::{PassStore, Repository, Scope};
use common::{KEY, mint, record};

const PROJECT: &str = "project-1";

fn claims(checkout_ref: &str, config_ref: &str) -> CircleciOidcClaims {
    CircleciOidcClaims {
        org_id: "org-1".into(),
        project_id: PROJECT.into(),
        user_id: "user-1".into(),
        checkout_source: "github.com/mockci/repo".into(),
        checkout_ref: checkout_ref.into(),
        config_source: "github.com/mockci/repo".into(),
        config_ref: config_ref.into(),
        job_id: "job-1".into(),
    }
}

fn token(store: &PassStore, claims: &CircleciOidcClaims) -> String {
    let grant = store.oidc().grant_circleci(claims).unwrap();
    let (status, token) = mint(store, &grant, "cigen");
    assert_eq!(status, 200);
    token
}

/// The scope `claims`'s record of a new key lands in.
fn scope_of(claims: &CircleciOidcClaims, key: &str) -> Scope {
    let store = PassStore::start().unwrap();
    store.set_circleci_default_branch(PROJECT, "main");
    assert_eq!(record(&store, &token(&store, claims), key), 201);
    let pass = store.passes().pop().unwrap();
    assert_eq!(pass.repository, Repository::Circleci(PROJECT.into()));
    pass.scope
}

#[test]
fn only_mains_checkout_under_mains_config_is_trusted() {
    let main = "refs/heads/main";
    let feature = "refs/heads/feature";
    assert_eq!(scope_of(&claims(main, main), KEY), Scope::Trusted);
    assert_eq!(
        scope_of(&claims(feature, feature), KEY),
        Scope::Ref(feature.into())
    );
    // `main` checked out under a branch's config is the branch's run, not main's.
    assert_eq!(
        scope_of(&claims(main, feature), KEY),
        Scope::Ref(main.into())
    );
    let mut other_config = claims(main, main);
    other_config.config_source = "github.com/someone/else".into();
    assert_eq!(scope_of(&other_config, KEY), Scope::Ref(main.into()));
}

#[test]
fn a_ref_that_isnt_a_ref_is_refused() {
    for (checkout, config) in [("main", "refs/heads/main"), ("refs/heads/main", "main")] {
        let store = PassStore::start().unwrap();
        let token = token(&store, &claims(checkout, config));
        assert_eq!(record(&store, &token, KEY), 403);
    }
}

#[test]
fn a_circleci_project_and_a_github_repository_never_share_passes() {
    let store = common::store();
    store.set_circleci_default_branch("1", "main");
    let circleci = token(&store, &{
        let mut claims = claims("refs/heads/main", "refs/heads/main");
        claims.project_id = "1".into();
        claims
    });
    assert_eq!(record(&store, &circleci, KEY), 201);
    let github = common::token(
        &store,
        &common::claims(1, "push", "refs/heads/main"),
        "cigen",
    );
    assert!(common::lookup(&store, &github, KEY).is_empty());
    assert_eq!(common::lookup(&store, &circleci, KEY), ["trusted"]);
}
