//! Who sent a request, from its token's claims only: its repository, its own scope, and
//! whether it may record.

use super::{RECORDING_EVENTS, Scope, State};
use crate::http::Response;
use crate::tokens::Claims;
use cigen_mockci::CircleciOidcClaims;

/// Whose passes they are: a GitHub repository by `repository_id`, or a CircleCI project by its
/// `project-id`. A GitHub repository and a CircleCI project never share passes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Repository {
    Github(u64),
    Circleci(String),
}

/// A CircleCI project the store serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleciProject {
    /// The organization whose issuer (`https://oidc.circleci.com/org/<org-id>`) signs its tokens
    pub org_id: String,
    /// `github.com/<org>/<repo>`: the only `checkout-source` and `config-source` it accepts
    pub repository: String,
}

/// Who sent a request, from its token's claims only.
pub(super) struct Caller {
    pub(super) repository: Repository,
    pub(super) scope: Scope,
    /// The commit and ref the token names; a CircleCI token names no commit.
    pub(super) sha: String,
    pub(super) git_ref: String,
    /// Why the caller may not record, if it may not.
    pub(super) refuse_record: Option<&'static str>,
    /// A push to the default branch itself (not a listed trusted ref): what may record a
    /// `changed_from_main:` baseline.
    pub(super) default_branch: bool,
}

impl State {
    /// Who the token says the caller is, or the refusal of a token the store won't serve.
    pub(super) fn caller(&self, claims: &Claims) -> Result<Caller, Response> {
        match claims {
            Claims::Github(claims) => {
                let git_ref = &claims.git_ref;
                if !git_ref.starts_with("refs/") {
                    return Err(not_a_ref());
                }
                let repository = Repository::Github(claims.repository_id);
                let push = claims.event_name == "push";
                let trusted = push && self.trusts(&repository, git_ref);
                Ok(Caller {
                    default_branch: push && self.is_default_branch(&repository, git_ref),
                    scope: own_scope(trusted, git_ref),
                    repository,
                    sha: claims.sha.clone(),
                    git_ref: git_ref.clone(),
                    refuse_record: (!RECORDING_EVENTS.contains(&claims.event_name.as_str()))
                        .then_some("this event may not record passes"),
                })
            }
            Claims::Circleci(claims) => self.circleci_caller(claims),
        }
    }

    /// A CircleCI job, only of a project the store serves, from its organization, building its
    /// repository. Refusing every other source keeps a fork build (which gets a token when a
    /// project passes secrets to forks) out: its `main` would otherwise pass for the project's,
    /// and its branches would share scopes with the project's branches of the same name.
    fn circleci_caller(&self, claims: &CircleciOidcClaims) -> Result<Caller, Response> {
        let Some(project) = self.circleci_projects.get(&claims.project_id) else {
            return Err(Response::error(
                403,
                "not a CircleCI project this store serves",
            ));
        };
        if claims.org_id != project.org_id {
            return Err(Response::error(
                401,
                "token from another organization's issuer",
            ));
        }
        let git_ref = &claims.checkout_ref;
        // CircleCI writes `unknown` for a ref it doesn't know.
        if !git_ref.starts_with("refs/") || !claims.config_ref.starts_with("refs/") {
            return Err(not_a_ref());
        }
        if claims.checkout_source != project.repository
            || claims.config_source != project.repository
        {
            return Err(Response::error(
                403,
                "the job builds another repository's code or config (a fork build?)",
            ));
        }
        let repository = Repository::Circleci(claims.project_id.clone());
        // The config decides what runs, so a checkout of `main` under a branch's config is that
        // branch's run, not `main`'s.
        let own_config = claims.config_ref == *git_ref;
        let trusted = own_config && self.trusts(&repository, git_ref);
        let not_ssh_rerun = claims.not_ssh_rerun();
        Ok(Caller {
            default_branch: own_config
                && not_ssh_rerun
                && self.is_default_branch(&repository, git_ref),
            scope: own_scope(trusted, git_ref),
            repository,
            sha: String::new(),
            git_ref: git_ref.clone(),
            // Whoever reruns a job with SSH can type anything into it. A token without the claim,
            // or with anything but `false`, counts as such a rerun.
            refuse_record: (!not_ssh_rerun).then_some("a job rerun with SSH may not record passes"),
        })
    }

    /// Whether `git_ref` is the repository's default branch.
    fn is_default_branch(&self, repository: &Repository, git_ref: &str) -> bool {
        self.default_branches
            .get(repository)
            .is_some_and(|branch| git_ref == format!("refs/heads/{branch}"))
    }

    /// Whether `git_ref` is the repository's default branch or a ref it lists as trusted.
    fn trusts(&self, repository: &Repository, git_ref: &str) -> bool {
        let default = self.is_default_branch(repository, git_ref);
        let listed = self
            .trusted_refs
            .get(repository)
            .is_some_and(|refs| refs.contains(git_ref));
        default || listed
    }
}

/// The trusted scope, or the ref's own.
fn own_scope(trusted: bool, git_ref: &str) -> Scope {
    if trusted {
        Scope::Trusted
    } else {
        Scope::Ref(git_ref.to_string())
    }
}

fn not_a_ref() -> Response {
    Response::error(403, "the token's `ref` isn't a ref")
}
