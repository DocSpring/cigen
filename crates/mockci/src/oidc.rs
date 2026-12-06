//! GitHub's OIDC tokens, as a job sees them. A job with `id-token: write` gets
//! `ACTIONS_ID_TOKEN_REQUEST_URL` and `ACTIONS_ID_TOKEN_REQUEST_TOKEN`; it requests a token
//! with `curl -H "Authorization: bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN"
//! "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=<aud>"` and gets `{"value": "<token>"}` back. The
//! token's claims describe the run, never what the job says about itself.
//!
//! A CircleCI job gets its token from `circleci run oidc get --v3 --claims '{"aud":"<aud>"}'`
//! (or `--aud <aud>`), which prints a V3 token whose claims (`CircleciOidcClaims`) say which
//! project, refs and config the pipeline runs; only `aud` can be chosen. mockci models only
//! `--v3`, not `$CIRCLE_OIDC_TOKEN*`, whose audience is the organization's id, nor
//! `--root-issuer`. A real token stays valid for an hour; mockci's ends with its job, which is
//! stricter.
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

/// The claims of a CircleCI V3 token (CircleCI's OpenID Connect reference, read 6 December
/// 2026). The token carries no commit and no event: what it says of the code is where the
/// checkout and the config came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleciOidcClaims {
    /// `oidc.circleci.com/org-id`; the issuer is `https://oidc.circleci.com/org/<org-id>`.
    pub org_id: String,
    /// `oidc.circleci.com/project-id`: the project's UUID, which a rename doesn't change.
    pub project_id: String,
    pub user_id: String,
    /// `oidc.circleci.com/checkout-source`: the repository checked out, `github.com/<org>/<repo>`.
    pub checkout_source: String,
    /// `oidc.circleci.com/checkout-ref`: `refs/heads/main`, …
    pub checkout_ref: String,
    /// `oidc.circleci.com/config-source`: the repository the pipeline's config came from.
    pub config_source: String,
    /// `oidc.circleci.com/config-ref`: the ref the config came from. A branch that edits its
    /// config still gets its own ref here, so it can't pass for `main`.
    pub config_ref: String,
    /// `oidc.circleci.com/job-id`
    pub job_id: String,
    /// `oidc.circleci.com/ssh-rerun`: whether the job is a rerun with SSH, where whoever reruns it
    /// can type anything. `Some(false)` by default (`Simulator::circleci_ssh_rerun` sets it);
    /// `None` leaves the claim out. Anything but `false` counts as a rerun.
    pub ssh_rerun: Option<serde_json::Value>,
}

impl CircleciOidcClaims {
    pub fn issuer(&self) -> String {
        format!("https://oidc.circleci.com/org/{}", self.org_id)
    }

    /// Whether the token says the job is no SSH rerun: the claim is exactly `false`.
    pub fn not_ssh_rerun(&self) -> bool {
        self.ssh_rerun == Some(serde_json::Value::Bool(false))
    }

    /// The token's payload for `audience`, as a V3 JWT carries it.
    pub fn payload(&self, audience: &str) -> serde_json::Value {
        let mut claims = serde_json::json!({
            "iss": self.issuer(),
            "sub": self.sub(),
            "aud": audience,
            "oidc.circleci.com/org-id": self.org_id,
            "oidc.circleci.com/project-id": self.project_id,
            "oidc.circleci.com/user-id": self.user_id,
            "oidc.circleci.com/checkout-source": self.checkout_source,
            "oidc.circleci.com/checkout-ref": self.checkout_ref,
            "oidc.circleci.com/config-source": self.config_source,
            "oidc.circleci.com/config-ref": self.config_ref,
            "oidc.circleci.com/job-id": self.job_id,
        });
        if let Some(rerun) = &self.ssh_rerun {
            claims["oidc.circleci.com/ssh-rerun"] = rerun.clone();
        }
        claims
    }

    /// `sub`, as an AWS trust policy matches it.
    pub fn sub(&self) -> String {
        format!(
            "org:{}:project:{}:user:{}:checkout-source:{}:checkout-ref:{}:config-source:{}:config-ref:{}",
            self.org_id,
            self.project_id,
            self.user_id,
            self.checkout_source,
            self.checkout_ref,
            self.config_source,
            self.config_ref
        )
    }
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
    /// A CircleCI job's grant: its `circleci run oidc get` trades it for a V3 token. `None`, the
    /// default, for a provider that issues GitHub's tokens only: CircleCI jobs then get none.
    fn grant_circleci(&self, _claims: &CircleciOidcClaims) -> Option<OidcGrant> {
        None
    }
    /// Called when the job holding `grant` ends, failed or not: GitHub's request token stops
    /// working then, and its ID tokens expire within minutes (CircleCI's within an hour).
    fn revoke(&self, grant: &OidcGrant);
}
