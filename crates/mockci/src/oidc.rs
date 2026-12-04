//! GitHub's OIDC tokens, as a job sees them. A job with `id-token: write` gets
//! `ACTIONS_ID_TOKEN_REQUEST_URL` and `ACTIONS_ID_TOKEN_REQUEST_TOKEN`; it requests a token
//! with `curl -H "Authorization: bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN"
//! "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=<aud>"` and gets `{"value": "<token>"}` back. The
//! token's claims describe the run, never what the job says about itself.
//!
//! mockci doesn't issue tokens itself: a test plugs in a provider (`Simulator::oidc_provider`),
//! such as the reference pass store's, which mints tokens it can verify later.

/// The claims of a run's OIDC token, as GitHub sets them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcClaims {
    pub repository: String,
    pub repository_id: u64,
    pub repository_owner_id: u64,
    /// `ref`: `refs/heads/main`, `refs/pull/1/merge`, …
    pub git_ref: String,
    pub event_name: String,
    pub sha: String,
    /// `<repository>/<workflow path>@<ref>`
    pub job_workflow_ref: String,
    pub run_id: i64,
    pub run_attempt: u32,
}

/// Where a job requests its token, and the bearer token for that request.
#[derive(Debug, Clone)]
pub struct OidcGrant {
    /// Ends in a query string, so a client appends `&audience=…`, as on GitHub.
    pub request_url: String,
    pub request_token: String,
}

/// Issues token requests for a run's claims.
pub trait OidcProvider {
    fn grant(&self, claims: &OidcClaims) -> OidcGrant;
    /// Called when the job holding `grant` ends, failed or not: GitHub's request token stops
    /// working then, and its ID tokens expire within minutes.
    fn revoke(&self, grant: &OidcGrant);
}
