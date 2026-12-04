//! Helpers for the pass store's scenarios: the planner fixture (`support::planner`) generated with
//! `pass_store:` pointing at the reference store (`crates/passstore`), which also hands the run's
//! jobs their OIDC tokens.

use super::fixture_repo::FixtureRepo;
use super::planner::fixture_with_store;
use super::skip::simulator;
use cigen_mockci::{Event, Simulator};
use cigen_passstore::{PassStore, Scope};

pub const REPOSITORY_ID: u64 = 42;

/// A store whose trusted branch is `main`, the planner fixture using it, and a simulator whose
/// jobs get the store's tokens.
pub fn setup() -> (FixtureRepo, PassStore, Simulator) {
    let store = PassStore::start().expect("start the pass store");
    store.set_default_branch(REPOSITORY_ID, "main");
    let repo = fixture_with_store(store.url());
    let mut sim = simulator(&repo);
    sim.repository_ids(REPOSITORY_ID, 7);
    sim.oidc_provider(store.oidc());
    (repo, store, sim)
}

pub fn pull_request(number: u64, sha: &str) -> Event {
    Event::PullRequest {
        number,
        head: format!("feature-{number}"),
        base: "main".into(),
        sha: sha.into(),
    }
}

/// Every pass the store holds, as `(job, scope)`, in the order they were recorded.
pub fn recorded(store: &PassStore) -> Vec<(String, Scope)> {
    let mut passes = store.passes();
    passes.sort_by_key(|pass| pass.recorded_at);
    passes
        .into_iter()
        .map(|pass| (pass.job, pass.scope))
        .collect()
}

/// The jobs with a pass in `scope`, sorted.
pub fn jobs_in(store: &PassStore, scope: &Scope) -> Vec<String> {
    let mut jobs: Vec<String> = recorded(store)
        .into_iter()
        .filter(|(_, pass)| pass == scope)
        .map(|(job, _)| job)
        .collect();
    jobs.sort();
    jobs.dedup();
    jobs
}
