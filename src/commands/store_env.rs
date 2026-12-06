//! The HTTP pass-record store as a GitHub Actions job sees it: the run's identity from GitHub's
//! environment, and the store's auth from the job's OIDC token request (or, without one, the
//! repository's id, for a fork pull request's tokenless read).

use anyhow::Result;
use cigen::store::{Auth, CALL_TIMEOUT, HttpStore, PassKey, RunIdentity, github_oidc_token};

/// The hashing scheme in pass keys: changes only when the hashing does.
pub const SCHEME: u32 = 1;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// The run, from `GITHUB_*` variables.
pub fn run_identity() -> RunIdentity {
    let parts = [
        env("GITHUB_SERVER_URL"),
        env("GITHUB_REPOSITORY"),
        env("GITHUB_RUN_ID"),
    ];
    let run_url = if parts.iter().any(String::is_empty) {
        String::new()
    } else {
        format!("{}/{}/actions/runs/{}", parts[0], parts[1], parts[2])
    };
    RunIdentity {
        event: env("GITHUB_EVENT_NAME"),
        git_ref: env("GITHUB_REF"),
        sha: env("GITHUB_SHA"),
        run_url,
        run_attempt: env("GITHUB_RUN_ATTEMPT").parse().unwrap_or(1),
        cigen_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// The store at `url`, signed in with the run's OIDC token, or `None` without a token request.
pub fn token_store(url: &str) -> Result<Option<HttpStore>> {
    Ok(github_oidc_token(CALL_TIMEOUT)?.map(|token| HttpStore::new(url, Auth::Token(token))))
}

/// The store at `url`, signed in with the run's OIDC token; without a token request, an
/// anonymous store for `GITHUB_REPOSITORY_ID`; with neither, `None`.
pub fn store(url: &str) -> Result<Option<HttpStore>> {
    if let Some(store) = token_store(url)? {
        return Ok(Some(store));
    }
    Ok(env("GITHUB_REPOSITORY_ID")
        .parse()
        .ok()
        .map(|repository_id| HttpStore::new(url, Auth::Anonymous { repository_id })))
}

/// Job `name`'s key at `hash`: an error for a hash no pass can have (`unplanned-…`, or empty
/// for a job that didn't pass) or a name a key can't hold.
pub fn key(generation: u32, name: &str, hash: &str) -> Result<PassKey> {
    PassKey::new(SCHEME, generation, name, hash)
}

/// Whether `hash` is one no pass can have: empty, or the `unplanned-…` value of a job the planner
/// didn't plan.
pub fn unplannable(hash: &str) -> bool {
    hash.is_empty() || super::unplanned::reason_of(hash).is_some()
}
