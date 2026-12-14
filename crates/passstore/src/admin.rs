//! What a store under test is told from outside the process: which tokens it accepts (signed
//! with a test key, `signed.rs`) and which repositories it knows (`POST /_admin/repository`,
//! authorized by that key), so `cigen-store-conformance` can drive the reference store as it
//! drives any other.

use crate::http::{Request, Response};
use crate::store::State;
use serde_json::{Value, json};

impl State {
    /// `POST /_admin/repository` `{"repository_id", "owner_id", "default_branch", "public",
    /// "trusted_refs"}`: makes the store know the repository. Only `repository_id` is required.
    pub fn admin_repository(&mut self, request: &Request) -> Response {
        let key = self.tokens.signing_key.as_deref();
        if key.is_none() || request.bearer() != key {
            return Response::error(401, "the admin endpoint takes the store's test key");
        }
        let Ok(body) = serde_json::from_slice::<Value>(&request.body) else {
            return Response::error(400, "body isn't JSON");
        };
        let Some(repository_id) = body["repository_id"].as_u64() else {
            return Response::error(400, "`repository_id` must be a number");
        };
        if let Some(branch) = body["default_branch"].as_str() {
            self.set_default_branch(repository_id, branch);
        }
        if body["public"] == true {
            self.set_public(repository_id);
        }
        for git_ref in body["trusted_refs"].as_array().into_iter().flatten() {
            if let Some(git_ref) = git_ref.as_str() {
                self.trust_ref(repository_id, git_ref);
            }
        }
        Response::json(200, &json!({ "repository_id": repository_id }))
    }
}
