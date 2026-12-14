//! The protocol, as DIRECTION.md specifies it ("The protocol"). The scope of every request comes
//! from the caller's OIDC token, never from its body:
//!
//! - **trusted:** a `push` to the repository's default branch, or to a ref listed as trusted;
//!   on CircleCI, a job whose checkout and config (`checkout-ref`, `config-ref`) both come from
//!   the project's default branch;
//! - **ref:** every other run, each ref in its own scope (`refs/pull/1/merge`).
//!
//! A repository whose default branch the store hasn't been told has no trusted scope until it
//! is: every run gets a ref scope, which never skips on `main` but is safe.
//!
//! A lookup with no token (a fork pull request's) names its repository in the body, and gets
//! trusted passes only, and only if the repository is public (`set_public`).
//!
//! A lookup reads the caller's own scope, then trusted. A record goes to the caller's own scope
//! only, so a pull request reads `main`'s passes but `main` never reads a pull request's. Only
//! the events in `RECORDING_EVENTS` may record (a CircleCI token names no event, so any CircleCI
//! job may, into its own scope). Repositories are told apart by `repository_id`, CircleCI projects
//! by `project-id`, never by name. A CircleCI token carries no commit, so its passes have no `sha`.

use crate::http::{Request, Response};
use crate::tokens::Tokens;
use caller::Caller;
pub use caller::{CircleciProject, Repository};

mod caller;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The audience a token must be minted for.
pub const AUDIENCE: &str = "cigen";
/// The most keys one lookup may ask about.
pub const MAX_LOOKUP_KEYS: usize = 256;
/// The events that run the code of the ref they're on, so their passes can go in its scope.
/// Every other event (`pull_request_target`, `workflow_run`, `issue_comment`, `check_run`,
/// `repository_dispatch`, …) runs the default branch's workflow on input it doesn't control,
/// such as a pull request it checks out, so it may look up but never record.
pub const RECORDING_EVENTS: &[&str] = &[
    "push",
    "pull_request",
    "merge_group",
    "workflow_dispatch",
    "schedule",
];

/// Where a pass lives. A typed scope, so no ref can name the trusted one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Trusted,
    /// One ref's own scope: `refs/pull/1/merge`
    Ref(String),
}

impl Scope {
    /// What a lookup says about a pass's scope: `trusted` or `ref`.
    fn kind(&self) -> &'static str {
        match self {
            Self::Trusted => "trusted",
            Self::Ref(_) => "ref",
        }
    }
}

/// A pass the store holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    pub repository: Repository,
    pub scope: Scope,
    pub key: String,
    pub job: String,
    /// What the recording run's token said, not what its body claimed (empty from CircleCI,
    /// whose token names no commit)
    pub sha: String,
    pub git_ref: String,
    pub run_url: String,
    pub cigen_version: String,
    /// The store's clock: 1 for the first record, and so on
    pub recorded_at: u64,
}

#[derive(Default)]
pub struct State {
    pub tokens: Tokens,
    default_branches: BTreeMap<Repository, String>,
    public: BTreeSet<u64>,
    trusted_refs: BTreeMap<Repository, BTreeSet<String>>,
    /// CircleCI projects the store serves, by `project-id`: their organization and repository.
    circleci_projects: BTreeMap<String, CircleciProject>,
    /// By repository, scope and key
    passes: BTreeMap<(Repository, Scope, String), Pass>,
    clock: u64,
}

impl State {
    pub fn set_default_branch(&mut self, repository_id: u64, branch: &str) {
        self.default_branches
            .insert(Repository::Github(repository_id), branch.to_string());
    }

    pub fn add_circleci_project(&mut self, project_id: &str, project: CircleciProject) {
        self.circleci_projects
            .insert(project_id.to_string(), project);
    }

    pub fn set_circleci_default_branch(&mut self, project_id: &str, branch: &str) {
        self.default_branches.insert(
            Repository::Circleci(project_id.to_string()),
            branch.to_string(),
        );
    }

    pub fn set_public(&mut self, repository_id: u64) {
        self.public.insert(repository_id);
    }

    pub fn trust_ref(&mut self, repository_id: u64, git_ref: &str) {
        self.trusted_refs
            .entry(Repository::Github(repository_id))
            .or_default()
            .insert(git_ref.to_string());
    }

    pub fn passes(&self) -> Vec<Pass> {
        self.passes.values().cloned().collect()
    }

    pub fn handle(&mut self, request: &Request) -> Response {
        let path = request.path().to_string();
        match (request.method.as_str(), path.as_str()) {
            ("GET", path) if path.starts_with("/_oidc/") => self.tokens.mint(request, &path[7..]),
            // No `Authorization` header at all: a malformed one is refused like a bad token.
            ("POST", "/v1/lookup") if !request.has_header("authorization") => {
                self.anonymous_lookup(request)
            }
            ("POST", "/v1/lookup") => self.authorized(request, Self::lookup),
            ("POST", "/v1/record") => self.authorized(request, Self::record),
            ("POST", "/_admin/repository") => self.admin_repository(request),
            _ => Response::error(404, "no such endpoint"),
        }
    }

    fn authorized(
        &mut self,
        request: &Request,
        handler: fn(&mut Self, &Caller, &Value) -> Response,
    ) -> Response {
        let claims = match self.tokens.claims(request, AUDIENCE) {
            Ok(claims) => claims,
            Err(refused) => return refused,
        };
        let caller = match self.caller(&claims) {
            Ok(caller) => caller,
            Err(refused) => return refused,
        };
        let Ok(body) = serde_json::from_slice::<Value>(&request.body) else {
            return Response::error(400, "body isn't JSON");
        };
        handler(self, &caller, &body)
    }

    /// A lookup without a token: trusted passes of a public repository named in the body.
    fn anonymous_lookup(&mut self, request: &Request) -> Response {
        let Ok(body) = serde_json::from_slice::<Value>(&request.body) else {
            return Response::error(400, "body isn't JSON");
        };
        let Some(repository_id) = body["repository_id"].as_u64() else {
            return Response::error(401, "no token, and no `repository_id`");
        };
        if !self.public.contains(&repository_id) {
            return Response::error(401, "no token, and the repository isn't public");
        }
        self.passes_for(&Repository::Github(repository_id), &[Scope::Trusted], &body)
    }

    fn lookup(&mut self, caller: &Caller, body: &Value) -> Response {
        self.passes_for(
            &caller.repository,
            &[caller.scope.clone(), Scope::Trusted],
            body,
        )
    }

    /// The passes for `body`'s keys in `repository`, looking in `scopes` in order.
    fn passes_for(&self, repository: &Repository, scopes: &[Scope], body: &Value) -> Response {
        let Some(keys) = body["keys"].as_array() else {
            return Response::error(400, "`keys` must be a list");
        };
        if keys.len() > MAX_LOOKUP_KEYS {
            return Response::error(400, "at most 256 keys per lookup");
        }
        let mut passed = Vec::new();
        for key in keys {
            let Some(key) = key.as_str().filter(|key| valid_key(key)) else {
                return Response::error(400, &format!("{key} isn't a cigen key"));
            };
            let found = scopes.iter().find_map(|scope| {
                self.passes
                    .get(&(repository.clone(), scope.clone(), key.to_string()))
            });
            if let Some(pass) = found {
                passed.push(json!({
                    "key": pass.key,
                    "scope": pass.scope.kind(),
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

    fn record(&mut self, caller: &Caller, body: &Value) -> Response {
        if let Some(reason) = caller.refuse_record {
            return Response::error(403, reason);
        }
        let (Some(key), Some(job)) = (body["key"].as_str(), body["job"].as_str()) else {
            return Response::error(400, "`key` and `job` are required");
        };
        if !valid_key(key) {
            return Response::error(400, &format!("`{key}` isn't a cigen key"));
        }
        let id = (
            caller.repository.clone(),
            caller.scope.clone(),
            key.to_string(),
        );
        if self.passes.contains_key(&id) {
            // A record is never changed.
            return Response::json(200, &json!({ "recorded": true }));
        }
        self.clock += 1;
        let text = |field: &str| body[field].as_str().unwrap_or_default().to_string();
        let pass = Pass {
            repository: caller.repository.clone(),
            scope: caller.scope.clone(),
            key: key.to_string(),
            job: job.to_string(),
            sha: caller.sha.clone(),
            git_ref: caller.git_ref.clone(),
            run_url: text("run_url"),
            cigen_version: text("cigen_version"),
            recorded_at: self.clock,
        };
        self.passes.insert(id, pass);
        Response::json(201, &json!({ "recorded": true }))
    }
}

/// `cigen/<scheme>/<generation>/<job id>/<hash>`, as DIRECTION.md specifies it and cigen's
/// client checks it: scheme and generation are numbers that fit in 32 bits with no leading
/// zero, the job id is letters, digits, `-` and `_`, and the hash is 64 lowercase hex characters.
pub fn valid_key(key: &str) -> bool {
    let number = |part: &str| {
        part.parse::<u32>().is_ok()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'))
    };
    let job_id = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let hash = |part: &str| {
        part.len() == 64
            && part
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    matches!(
        key.split('/').collect::<Vec<_>>().as_slice(),
        ["cigen", scheme, generation, job, digest]
            if number(scheme) && number(generation) && job_id(job) && hash(digest)
    )
}

#[cfg(test)]
mod tests {
    use super::valid_key;

    #[test]
    fn keys_must_have_cigens_shape() {
        let hash = "9f2c".repeat(16);
        assert!(valid_key(&format!("cigen/1/0/test/{hash}")));
        assert!(valid_key(&format!(
            "cigen/12/3/build_linux-arm/{}",
            "00ff".repeat(16)
        )));
        assert!(valid_key(&format!("cigen/4294967295/0/test/{hash}")));
        for bad in [
            format!("cigen/1/0/test/{}", &hash[1..]),
            format!("cigen/1/0/test/{hash}0"),
            format!("cigen/01/0/test/{hash}"),
            format!("cigen/1/00/test/{hash}"),
            format!("cigen/4294967296/0/test/{hash}"),
            format!("cigen/1/0/test/{}", hash.to_uppercase()),
        ] {
            assert!(!valid_key(&bad), "{bad}");
        }
        for bad in [
            "cigen/1/0/test",
            "cigen/1/0/test/9f2c/extra",
            "cigen/x/0/test/9f2c",
            "cigen/1/0//9f2c",
            "cigen/1/0/te st/9f2c",
            "cigen/1/0/test/9F2C",
            "other/1/0/test/9f2c",
        ] {
            assert!(!valid_key(bad), "{bad}");
        }
    }
}
