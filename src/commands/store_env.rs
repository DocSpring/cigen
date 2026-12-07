//! The pass-record store as a GitHub Actions or CircleCI job sees it: the run's identity from
//! the CI's environment, and the store's auth. On CircleCI (`CIRCLECI=true`), only the HTTP store,
//! with the job's V3 OIDC token from `circleci run oidc get`; a fork build gets no token, so it
//! neither reads nor records. The HTTP store takes the job's OIDC token (or, without
//! one, the repository's id, for a fork pull request's tokenless read); an S3 bucket
//! (`--store-url s3://<bucket>/<prefix>`) takes the key in `AWS_ACCESS_KEY_ID` and
//! `AWS_SECRET_ACCESS_KEY`, which a fork's pull request doesn't get.

use anyhow::{Context as _, Result, bail};
use cigen::store::{
    Auth, CALL_TIMEOUT, CIRCLECI_EVENT, HttpStore, LOOKUP_DEADLINE, PassKey, PassStore,
    RunIdentity, S3Credentials, S3Location, S3Store, circleci_oidc_token, github_oidc_token,
};
use clap::Args;
use std::time::{Duration, Instant};

/// Where an S3 bucket's API is, for `--store-url s3://…`.
#[derive(Debug, Clone, Default, Args)]
pub struct S3Args {
    /// The bucket's region (`auto` for Cloudflare R2), for an `s3://` store
    #[arg(long = "s3-region")]
    pub region: Option<String>,

    /// The S3 API's base URL, for an `s3://` store; AWS's regional endpoint when left out
    #[arg(long = "s3-endpoint")]
    pub endpoint: Option<String>,

    /// The repository whose passes these are (`github.repository_id`), for an `s3://` store: its
    /// passes live under `<prefix><repository>/`, so repositories sharing a bucket never read
    /// each other's
    #[arg(long = "s3-repository")]
    pub repository: Option<String>,
}

/// The hashing scheme in pass keys: changes only when the hashing does.
pub const SCHEME: u32 = 1;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// Whether this is a CircleCI job.
pub fn on_circleci() -> bool {
    env("CIRCLECI") == "true"
}

/// Whether this runs under `act`, which sets `ACT=true` in every step's environment. Matched
/// without case, as the generated `env.ACT != 'true'` compares.
pub fn under_act() -> bool {
    env("ACT").eq_ignore_ascii_case("true")
}

/// The run, from `GITHUB_*` variables, or a CircleCI job's `CIRCLE_*` ones.
pub fn run_identity() -> RunIdentity {
    if on_circleci() {
        return RunIdentity {
            event: CIRCLECI_EVENT.to_string(),
            git_ref: format!("refs/heads/{}", env("CIRCLE_BRANCH")),
            sha: env("CIRCLE_SHA1"),
            run_url: env("CIRCLE_BUILD_URL"),
            run_attempt: 1,
            cigen_version: env!("CARGO_PKG_VERSION").to_string(),
        };
    }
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

/// The S3 bucket `url` names (`s3://<bucket>/<prefix>`), or `None` for any other URL.
fn s3_location(url: &str, s3: &S3Args) -> Result<Option<S3Location>> {
    let Some(rest) = url.strip_prefix("s3://") else {
        return Ok(None);
    };
    let (bucket, prefix) = rest.split_once('/').unwrap_or((rest, ""));
    if bucket.is_empty() {
        bail!("`{url}` names no bucket: use `s3://<bucket>/<prefix>`");
    }
    let region = s3
        .region
        .clone()
        .with_context(|| format!("`{url}` needs `--s3-region` (`auto` for Cloudflare R2)"))?;
    let repository = s3
        .repository
        .clone()
        .filter(|repository| !repository.is_empty())
        .with_context(|| {
            format!("`{url}` needs `--s3-repository` (the repository's id, `github.repository_id`)")
        })?;
    Ok(Some(S3Location {
        endpoint: s3.endpoint.clone(),
        bucket: bucket.to_string(),
        region,
        prefix: prefix.to_string(),
        repository,
    }))
}

/// The bucket's key from `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`, if both are set.
fn s3_store(location: &S3Location, deadline: Duration) -> Result<Option<Box<dyn PassStore>>> {
    let (id, secret) = (env("AWS_ACCESS_KEY_ID"), env("AWS_SECRET_ACCESS_KEY"));
    if id.is_empty() || secret.is_empty() {
        return Ok(None);
    }
    let store = S3Store::new(location, S3Credentials::new(&id, &secret))?
        .with_timeouts(CALL_TIMEOUT, deadline);
    Ok(Some(Box::new(store)))
}

/// The store at `url` to record in: signed in with the run's OIDC token, or with the bucket's
/// key; `None` without either.
pub fn token_store(url: &str, s3: &S3Args) -> Result<Option<Box<dyn PassStore>>> {
    if let Some(location) = s3_location(url, s3)? {
        return s3_store(&location, LOOKUP_DEADLINE);
    }
    if on_circleci() {
        let token = circleci_oidc_token(CALL_TIMEOUT)?;
        return Ok(Some(Box::new(HttpStore::new(url, Auth::Token(token)))));
    }
    Ok(github_oidc_token(CALL_TIMEOUT)?
        .map(|token| Box::new(HttpStore::new(url, Auth::Token(token))) as Box<dyn PassStore>))
}

/// The store at `url` to look passes up in, within `deadline`: signed in with the run's OIDC
/// token, or with the bucket's key; for the HTTP store without a token request, anonymous for
/// `GITHUB_REPOSITORY_ID`; with none of these, `None`.
pub fn store(url: &str, s3: &S3Args, deadline: Duration) -> Result<Option<Box<dyn PassStore>>> {
    if let Some(location) = s3_location(url, s3)? {
        return s3_store(&location, deadline);
    }
    // The token request and the lookup share `deadline`.
    let start = Instant::now();
    let http = |auth| {
        HttpStore::new(url, auth)
            .with_timeouts(CALL_TIMEOUT, deadline.saturating_sub(start.elapsed()))
    };
    if on_circleci() {
        let token = circleci_oidc_token(CALL_TIMEOUT.min(deadline))?;
        return Ok(Some(Box::new(http(Auth::Token(token)))));
    }
    if let Some(token) = github_oidc_token(CALL_TIMEOUT)? {
        return Ok(Some(Box::new(http(Auth::Token(token)))));
    }
    Ok(env("GITHUB_REPOSITORY_ID")
        .parse()
        .ok()
        .map(|repository_id| {
            Box::new(http(Auth::Anonymous { repository_id })) as Box<dyn PassStore>
        }))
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
