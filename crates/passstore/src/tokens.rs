//! GitHub's and CircleCI's side of OIDC, as far as the store needs it. mockci hands each job
//! with `id-token: write` (on CircleCI, every job but a fork build's) a token request (a URL and
//! a request token); the job (on CircleCI, its `circleci run oidc get`) trades it at
//! `GET /_oidc/<grant>?audience=…` for an ID token, which it sends to the store. Grants, request
//! tokens and ID tokens are unguessable, and all of them stop working when the job ends, standing
//! in for GitHub's per-job request token and the ID token's short expiry.

use crate::http::{Request, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cigen_mockci::{CircleciOidcClaims, OidcClaims};
use serde_json::json;
use std::collections::BTreeMap;
use std::hash::{BuildHasher, RandomState};

/// Whose token it is: a GitHub run's or a CircleCI job's, each with its issuer's claims.
#[derive(Debug, Clone)]
pub enum Claims {
    Github(OidcClaims),
    Circleci(CircleciOidcClaims),
}

struct Grant {
    request_token: String,
    claims: Claims,
}

struct Minted {
    claims: Claims,
    audience: String,
    /// The grant it was minted under, so revoking the grant revokes it too
    grant: String,
}

#[derive(Default)]
pub struct Tokens {
    /// Randomly keyed SipHash: hashing a counter with it gives values nobody can predict.
    hasher: RandomState,
    counter: u64,
    /// By grant id
    grants: BTreeMap<String, Grant>,
    /// By ID token
    minted: BTreeMap<String, Minted>,
    /// The key of tokens signed outside the store (`crate::signed`), when it accepts them.
    pub signing_key: Option<String>,
}

impl Tokens {
    /// 128 unpredictable bits, as hex.
    fn secret(&mut self) -> String {
        self.counter += 1;
        let high = self.hasher.hash_one((self.counter, 0u8));
        let low = self.hasher.hash_one((self.counter, 1u8));
        format!("{high:016x}{low:016x}")
    }

    /// Registers a job's token request, returning its grant id and request token.
    pub fn grant(&mut self, claims: Claims) -> (String, String) {
        let id = self.secret();
        let request_token = self.secret();
        let grant = Grant {
            request_token: request_token.clone(),
            claims,
        };
        self.grants.insert(id.clone(), grant);
        (id, request_token)
    }

    /// Ends the grant whose request token this is, and every ID token minted under it.
    pub fn revoke(&mut self, request_token: &str) {
        let ended: Vec<String> = self
            .grants
            .iter()
            .filter(|(_, grant)| grant.request_token == request_token)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ended {
            self.grants.remove(id);
        }
        self.minted.retain(|_, token| !ended.contains(&token.grant));
    }

    /// `GET /_oidc/<grant>`: the job's request token buys an ID token for an audience.
    pub fn mint(&mut self, request: &Request, grant_id: &str) -> Response {
        let Some(grant) = self.grants.get(grant_id) else {
            return Response::error(404, "unknown or ended token request");
        };
        if request.bearer() != Some(grant.request_token.as_str()) {
            return Response::error(401, "bad request token");
        }
        let Some(audience) = request.query("audience") else {
            return Response::error(400, "no audience");
        };
        let minted = Minted {
            claims: grant.claims.clone(),
            audience: audience.to_string(),
            grant: grant_id.to_string(),
        };
        // A CircleCI V3 token is a JWT, whose payload the job can read (its `ssh-rerun` claim):
        // `<header>.<payload>.<secret>`. The store still knows a token only by its whole text,
        // so the readable part proves nothing on its own.
        let token = match &minted.claims {
            Claims::Github(_) => self.secret(),
            Claims::Circleci(claims) => {
                let encode = |value: serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
                format!(
                    "{}.{}.{}",
                    encode(json!({ "alg": "none", "typ": "JWT" })),
                    encode(claims.payload(audience)),
                    self.secret()
                )
            }
        };
        self.minted.insert(token.clone(), minted);
        Response::json(200, &json!({ "value": token }))
    }

    /// The claims of the request's bearer token, if it's live and minted for `audience`.
    pub fn claims(&self, request: &Request, audience: &str) -> Result<Claims, Response> {
        let signed = (self.signing_key.as_deref())
            .and_then(|key| crate::signed::verify(request.bearer()?, key));
        if let Some((claims, minted_for)) = signed {
            if minted_for != audience {
                return Err(Response::error(401, "token signed for another audience"));
            }
            return Ok(Claims::Github(claims));
        }
        let Some(minted) = request.bearer().and_then(|token| self.minted.get(token)) else {
            return Err(Response::error(401, "no valid token"));
        };
        if minted.audience != audience {
            return Err(Response::error(401, "token minted for another audience"));
        }
        Ok(minted.claims.clone())
    }
}
