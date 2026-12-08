//! CircleCI's V3 tokens: the store serves only projects it knows, each from one organization and
//! one repository, and a pass is trusted only when the job's checkout and its config both come
//! from the project's default branch, so a branch can't pass for `main` by checking `main` out
//! under its own config, and a fork's `main` never passes for the project's.

mod common;

use cigen_mockci::{CircleciOidcClaims, OidcProvider};
use cigen_passstore::{PassStore, Repository, Scope};
use common::{KEY, mint, record};

const ORG: &str = "org-1";
const PROJECT: &str = "project-1";
const REPOSITORY: &str = "github.com/mockci/repo";

fn claims(checkout_ref: &str, config_ref: &str) -> CircleciOidcClaims {
    CircleciOidcClaims {
        org_id: ORG.into(),
        project_id: PROJECT.into(),
        user_id: "user-1".into(),
        checkout_source: REPOSITORY.into(),
        checkout_ref: checkout_ref.into(),
        config_source: REPOSITORY.into(),
        config_ref: config_ref.into(),
        job_id: "job-1".into(),
        ssh_rerun: Some(serde_json::Value::Bool(false)),
    }
}

fn token(store: &PassStore, claims: &CircleciOidcClaims) -> String {
    let grant = store.oidc().grant_circleci(claims).unwrap();
    let (status, token) = mint(store, &grant, "cigen");
    assert_eq!(status, 200);
    token
}

/// A store that serves `PROJECT` and trusts its `main`.
fn store() -> PassStore {
    let store = PassStore::start().unwrap();
    store.add_circleci_project(ORG, PROJECT, REPOSITORY);
    store.set_circleci_default_branch(PROJECT, "main");
    store
}

/// The status of `claims`'s record of `KEY` in a fresh store, and the scope it landed in.
fn record_as(claims: &CircleciOidcClaims) -> (u16, Option<Scope>) {
    let store = store();
    let status = record(&store, &token(&store, claims), KEY);
    let pass = store.passes().pop();
    if let Some(pass) = &pass {
        assert_eq!(pass.repository, Repository::Circleci(PROJECT.into()));
    }
    (status, pass.map(|pass| pass.scope))
}

const MAIN: &str = "refs/heads/main";
const FEATURE: &str = "refs/heads/feature";

#[test]
fn only_mains_checkout_under_mains_config_is_trusted() {
    assert_eq!(record_as(&claims(MAIN, MAIN)), (201, Some(Scope::Trusted)));
    assert_eq!(
        record_as(&claims(FEATURE, FEATURE)),
        (201, Some(Scope::Ref(FEATURE.into())))
    );
    // `main` checked out under a branch's config is the branch's run, not main's.
    assert_eq!(
        record_as(&claims(MAIN, FEATURE)),
        (201, Some(Scope::Ref(MAIN.into())))
    );
}

#[test]
fn a_fork_build_is_refused_even_from_the_forks_main() {
    for (checkout, config) in [
        ("github.com/attacker/repo", "github.com/attacker/repo"),
        (REPOSITORY, "github.com/attacker/repo"),
        ("github.com/attacker/repo", REPOSITORY),
    ] {
        for git_ref in [MAIN, FEATURE] {
            let mut fork = claims(git_ref, git_ref);
            fork.checkout_source = checkout.into();
            fork.config_source = config.into();
            assert_eq!(record_as(&fork), (403, None), "{fork:?}");
        }
    }
    // Nor can it read: the project's `main` pass stays the project's.
    let store = store();
    assert_eq!(
        record(&store, &token(&store, &claims(MAIN, MAIN)), KEY),
        201
    );
    let mut fork = claims(FEATURE, FEATURE);
    fork.checkout_source = "github.com/attacker/repo".into();
    let (status, _) = common::send(
        store.url(),
        "POST",
        "/v1/lookup",
        &token(&store, &fork),
        &format!(r#"{{"keys":["{KEY}"]}}"#),
    );
    assert_eq!(status, 403);
}

#[test]
fn a_token_from_another_organization_or_project_is_refused() {
    let mut other_org = claims(MAIN, MAIN);
    other_org.org_id = "org-2".into();
    assert_eq!(record_as(&other_org), (401, None));
    for project in ["project-2", ""] {
        let mut other = claims(MAIN, MAIN);
        other.project_id = project.into();
        assert_eq!(record_as(&other), (403, None), "{project:?}");
    }
}

#[test]
fn a_job_rerun_with_ssh_may_read_but_never_record() {
    let mut rerun = claims(MAIN, MAIN);
    // A missing claim, or one that isn't a boolean, counts as a rerun.
    for claim in [
        Some(serde_json::Value::Bool(true)),
        None,
        Some(serde_json::Value::String("false".into())),
    ] {
        rerun.ssh_rerun = claim.clone();
        assert_eq!(record_as(&rerun), (403, None), "{claim:?}");
    }
    rerun.ssh_rerun = Some(serde_json::Value::Bool(true));
    let store = store();
    assert_eq!(
        record(&store, &token(&store, &claims(MAIN, MAIN)), KEY),
        201
    );
    assert_eq!(
        common::lookup(&store, &token(&store, &rerun), KEY),
        ["trusted"]
    );
}

#[test]
fn a_ref_that_isnt_a_ref_is_refused() {
    for (checkout, config) in [(MAIN, "unknown"), ("unknown", MAIN), ("main", MAIN)] {
        assert_eq!(record_as(&claims(checkout, config)), (403, None));
    }
}

#[test]
fn a_circleci_project_and_a_github_repository_never_share_passes() {
    let store = common::store();
    store.add_circleci_project(ORG, "1", REPOSITORY);
    store.set_circleci_default_branch("1", "main");
    let circleci = token(&store, &{
        let mut claims = claims(MAIN, MAIN);
        claims.project_id = "1".into();
        claims
    });
    assert_eq!(record(&store, &circleci, KEY), 201);
    let github = common::token(&store, &common::claims(1, "push", MAIN), "cigen");
    assert!(common::lookup(&store, &github, KEY).is_empty());
    assert_eq!(common::lookup(&store, &circleci, KEY), ["trusted"]);
}
