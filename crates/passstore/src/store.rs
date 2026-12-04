//! The protocol, as DIRECTION.md specifies it ("The protocol"). The scope of every request comes
//! from the caller's OIDC token, never from its body:
//!
//! - **trusted:** a `push` to the repository's default branch, or to a ref listed as trusted;
//! - **ref:** every other run, each ref in its own scope (`refs/pull/1/merge`).
//!
//! A lookup reads the caller's own scope, then trusted. A record goes to the caller's own scope
//! only, so a pull request reads `main`'s passes but `main` never reads a pull request's.
//! Repositories are told apart by `repository_id`, never by name.

use crate::http::{Request, Response};
use cigen_mockci::OidcClaims;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The audience a token must be minted for.
pub const AUDIENCE: &str = "cigen";
/// The most keys one lookup may ask about.
pub const MAX_LOOKUP_KEYS: usize = 256;
/// Events that run trusted code on untrusted input: they may look up but never record.
const NEVER_RECORD: &[&str] = &["pull_request_target", "workflow_run"];
const TRUSTED: &str = "trusted";

/// A pass the store holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    pub repository_id: u64,
    /// `trusted`, or the ref whose scope it's in
    pub scope: String,
    pub key: String,
    pub job: String,
    /// What the recording run's token said, not what its body claimed
    pub sha: String,
    pub git_ref: String,
    pub run_url: String,
    pub cigen_version: String,
    /// The store's clock: 1 for the first record, and so on
    pub recorded_at: u64,
}

#[derive(Default)]
pub struct State {
    default_branches: BTreeMap<u64, String>,
    trusted_refs: BTreeMap<u64, BTreeSet<String>>,
    /// Token requests mockci handed to jobs: id → (request token, claims)
    grants: BTreeMap<String, (String, OidcClaims)>,
    /// Minted OIDC tokens: token → (claims, audience)
    tokens: BTreeMap<String, (OidcClaims, String)>,
    /// By repository, scope and key
    passes: BTreeMap<(u64, String, String), Pass>,
    clock: u64,
    next_id: u64,
}

impl State {
    pub fn set_default_branch(&mut self, repository_id: u64, branch: &str) {
        self.default_branches
            .insert(repository_id, branch.to_string());
    }

    pub fn trust_ref(&mut self, repository_id: u64, git_ref: &str) {
        self.trusted_refs
            .entry(repository_id)
            .or_default()
            .insert(git_ref.to_string());
    }

    pub fn passes(&self) -> Vec<Pass> {
        self.passes.values().cloned().collect()
    }

    /// Registers a token request for a job, returning its id and request token.
    pub fn grant(&mut self, claims: &OidcClaims) -> (String, String) {
        self.next_id += 1;
        let id = format!("grant-{}", self.next_id);
        let token = format!("request-{}", self.next_id);
        self.grants
            .insert(id.clone(), (token.clone(), claims.clone()));
        (id, token)
    }

    pub fn handle(&mut self, request: &Request) -> Response {
        let path = request.path().to_string();
        match (request.method.as_str(), path.as_str()) {
            ("GET", path) if path.starts_with("/_oidc/") => self.mint(request, &path[7..]),
            ("POST", "/v1/lookup") => self.authorized(request, Self::lookup),
            ("POST", "/v1/record") => self.authorized(request, Self::record),
            _ => Response::error(404, "no such endpoint"),
        }
    }

    /// GitHub's token endpoint: the job's request token buys an OIDC token for an audience.
    fn mint(&mut self, request: &Request, id: &str) -> Response {
        let Some((token, claims)) = self.grants.get(id) else {
            return Response::error(404, "unknown token request");
        };
        if request.bearer() != Some(token.as_str()) {
            return Response::error(401, "bad request token");
        }
        let Some(audience) = request.query("audience") else {
            return Response::error(400, "no audience");
        };
        let claims = claims.clone();
        self.next_id += 1;
        let id_token = format!("oidc-{}", self.next_id);
        self.tokens
            .insert(id_token.clone(), (claims, audience.to_string()));
        Response::json(200, &json!({ "value": id_token }))
    }

    fn authorized(
        &mut self,
        request: &Request,
        handler: fn(&mut Self, &OidcClaims, &Value) -> Response,
    ) -> Response {
        let Some((claims, audience)) = request.bearer().and_then(|t| self.tokens.get(t)) else {
            return Response::error(401, "no valid token");
        };
        if audience != AUDIENCE {
            return Response::error(401, "token minted for another audience");
        }
        let claims = claims.clone();
        let Ok(body) = serde_json::from_slice::<Value>(&request.body) else {
            return Response::error(400, "body isn't JSON");
        };
        handler(self, &claims, &body)
    }

    fn scope_of(&self, claims: &OidcClaims) -> String {
        let default = self
            .default_branches
            .get(&claims.repository_id)
            .map_or("main", String::as_str);
        let listed = self
            .trusted_refs
            .get(&claims.repository_id)
            .is_some_and(|refs| refs.contains(&claims.git_ref));
        let trusted = claims.event_name == "push"
            && (claims.git_ref == format!("refs/heads/{default}") || listed);
        if trusted {
            TRUSTED.to_string()
        } else {
            claims.git_ref.clone()
        }
    }

    fn lookup(&mut self, claims: &OidcClaims, body: &Value) -> Response {
        let Some(keys) = body["keys"].as_array() else {
            return Response::error(400, "`keys` must be a list");
        };
        if keys.len() > MAX_LOOKUP_KEYS {
            return Response::error(400, "at most 256 keys per lookup");
        }
        let own = self.scope_of(claims);
        let mut passed = Vec::new();
        for key in keys.iter().filter_map(Value::as_str) {
            let found = [own.as_str(), TRUSTED].into_iter().find_map(|scope| {
                self.passes
                    .get(&(claims.repository_id, scope.to_string(), key.to_string()))
            });
            if let Some(pass) = found {
                passed.push(json!({
                    "key": pass.key,
                    "scope": if pass.scope == TRUSTED { "trusted" } else { "ref" },
                    "sha": pass.sha,
                    "ref": pass.git_ref,
                    "run_url": pass.run_url,
                    "recorded_at": pass.recorded_at,
                    "cigen_version": pass.cigen_version,
                }));
            }
        }
        Response::json(200, &json!({ "passed": passed }))
    }

    fn record(&mut self, claims: &OidcClaims, body: &Value) -> Response {
        if NEVER_RECORD.contains(&claims.event_name.as_str()) {
            return Response::error(403, "this event may not record passes");
        }
        let (Some(key), Some(job)) = (body["key"].as_str(), body["job"].as_str()) else {
            return Response::error(400, "`key` and `job` are required");
        };
        if !key.starts_with("cigen/") {
            return Response::error(400, "keys start with `cigen/`");
        }
        let scope = self.scope_of(claims);
        let id = (claims.repository_id, scope.clone(), key.to_string());
        if self.passes.contains_key(&id) {
            // A record is never changed.
            return Response::json(200, &json!({ "recorded": true }));
        }
        self.clock += 1;
        let text = |field: &str| body[field].as_str().unwrap_or_default().to_string();
        let pass = Pass {
            repository_id: claims.repository_id,
            scope,
            key: key.to_string(),
            job: job.to_string(),
            sha: claims.sha.clone(),
            git_ref: claims.git_ref.clone(),
            run_url: text("run_url"),
            cigen_version: text("cigen_version"),
            recorded_at: self.clock,
        };
        self.passes.insert(id, pass);
        Response::json(201, &json!({ "recorded": true }))
    }
}
