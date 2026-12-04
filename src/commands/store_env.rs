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
    let run_url = format!(
        "{}/{}/actions/runs/{}",
        env("GITHUB_SERVER_URL"),
        env("GITHUB_REPOSITORY"),
        env("GITHUB_RUN_ID")
    );
    RunIdentity {
        event: env("GITHUB_EVENT_NAME"),
        git_ref: env("GITHUB_REF"),
        sha: env("GITHUB_SHA"),
        run_url,
        run_attempt: env("GITHUB_RUN_ATTEMPT").parse().unwrap_or(1),
        cigen_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// The store at `url`, signed in with the run's OIDC token; without a token request, an
/// anonymous store for `GITHUB_REPOSITORY_ID`; with neither, `None`.
pub fn store(url: &str) -> Result<Option<HttpStore>> {
    if let Some(token) = github_oidc_token(CALL_TIMEOUT)? {
        return Ok(Some(HttpStore::new(url, Auth::Token(token))));
    }
    Ok(env("GITHUB_REPOSITORY_ID")
        .parse()
        .ok()
        .map(|repository_id| HttpStore::new(url, Auth::Anonymous { repository_id })))
}

/// Job `name`'s key at `hash`, or `None` for a hash no pass can have (`unplanned-…`).
pub fn key(generation: u32, name: &str, hash: &str) -> Option<PassKey> {
    PassKey::new(SCHEME, generation, name, hash).ok()
}
