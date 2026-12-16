//! Pass-record stores (DIRECTION.md, "The store trait"): where a planner looks up which jobs
//! already passed at their hash, and where a run records the jobs it passed.
//!
//! The GitHub Actions cache is the default store, and it lives in the generated workflow
//! (lookup-only cache restores and saves), not here. This module holds the stores cigen talks
//! to itself: the HTTP protocol (`http.rs`), which VisualCI implements, and an S3-compatible
//! bucket (`s3.rs`).
//!
//! Every store fails open. A lookup that fails, for any reason, is an error, and an error
//! means "no passes": every job runs. A record that fails leaves no pass, which only costs a
//! rerun next time.

mod baselines;
mod http;
mod key;
mod oidc;
mod s3;

pub use http::{Auth, CALL_TIMEOUT, HttpStore, LOOKUP_DEADLINE, MAX_LOOKUP_KEYS, may_carry_token};
pub use key::{BaselineKey, PassKey};
pub use oidc::{AUDIENCE, circleci_oidc_token, github_oidc_token, request_oidc_token};
pub use s3::{S3Credentials, S3Location, S3Store};

use anyhow::Result;
use std::collections::BTreeMap;

/// The events that may record passes: those that run the code of the ref they're on.
pub use crate::github_events::RECORDING_EVENTS;

/// The `event` of a CircleCI job's run identity: CircleCI's token names no event.
pub const CIRCLECI_EVENT: &str = "circleci";

/// The run asking: what a record says about who wrote it. A store that authenticates the run
/// (the HTTP store, with an OIDC token) decides the scope from the token, never from this.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunIdentity {
    /// `github.event_name`
    pub event: String,
    /// `github.ref`: `refs/heads/main`, `refs/pull/1/merge`
    pub git_ref: String,
    pub sha: String,
    pub run_url: String,
    pub run_attempt: u32,
    pub cigen_version: String,
}

impl RunIdentity {
    /// Whether this run's event may record passes (`RECORDING_EVENTS`), or it's a CircleCI job,
    /// which runs its own ref's code under its own config whatever started its pipeline.
    pub fn may_record(&self) -> bool {
        self.event == CIRCLECI_EVENT || RECORDING_EVENTS.contains(&self.event.as_str())
    }
}

/// A pass: who recorded it. Lookups fill in what the store says; a record sends `job`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassRecord {
    /// The job's generated name (records only: lookups don't return it)
    pub job: String,
    /// Where the store found it: `trusted` or `ref` (lookups only)
    pub scope: String,
    pub sha: String,
    pub git_ref: String,
    pub run_url: String,
    /// When the store says it was recorded, as it wrote it (lookups only)
    pub recorded_at: String,
    pub cigen_version: String,
}

/// Whether a store kept a pass it was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    Yes,
    /// The store answered, and won't keep it (over its quota or rate limit): expected, and
    /// only costs a rerun next time
    No(String),
}

pub trait PassStore {
    /// The keys among `keys` that have a pass this run may trust. An error means "no passes".
    fn lookup(&self, run: &RunIdentity, keys: &[PassKey]) -> Result<BTreeMap<PassKey, PassRecord>>;

    /// Records a pass, in the scope of the run that earned it: `Recorded::No` when the store
    /// declines (over quota), an error when it's broken, unreachable or refuses the run. Neither
    /// changes the job's result.
    fn record(&self, run: &RunIdentity, key: &PassKey, record: &PassRecord) -> Result<Recorded>;
}
