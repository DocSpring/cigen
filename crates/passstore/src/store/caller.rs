//! Who sent a request, from its token's claims only: its repository, its own scope, and
//! whether it may record.

use super::{RECORDING_EVENTS, Scope, State};
use crate::tokens::Claims;

/// Whose passes they are: a GitHub repository by `repository_id`, or a CircleCI project by its
/// `project-id`. A GitHub repository and a CircleCI project never share passes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Repository {
    Github(u64),
    Circleci(String),
}

/// Who sent a request, from its token's claims only.
pub(super) struct Caller {
    pub(super) repository: Repository,
    pub(super) scope: Scope,
    /// The commit and ref the token names; a CircleCI token names no commit.
    pub(super) sha: String,
    pub(super) git_ref: String,
    pub(super) may_record: bool,
}

impl State {
    /// Who the token says the caller is, or `None` if a ref it names doesn't start with `refs/`.
    pub(super) fn caller(&self, claims: &Claims) -> Option<Caller> {
        match claims {
            Claims::Github(claims) => {
                let git_ref = &claims.git_ref;
                if !git_ref.starts_with("refs/") {
                    return None;
                }
                let repository = Repository::Github(claims.repository_id);
                let trusted = claims.event_name == "push" && self.trusts(&repository, git_ref);
                Some(Caller {
                    scope: own_scope(trusted, git_ref),
                    repository,
                    sha: claims.sha.clone(),
                    git_ref: git_ref.clone(),
                    may_record: RECORDING_EVENTS.contains(&claims.event_name.as_str()),
                })
            }
            Claims::Circleci(claims) => {
                let git_ref = &claims.checkout_ref;
                if !git_ref.starts_with("refs/") || !claims.config_ref.starts_with("refs/") {
                    return None;
                }
                let repository = Repository::Circleci(claims.project_id.clone());
                // The config decides what runs, so a checkout of `main` under a branch's config
                // (or another repository's) is that branch's, not `main`'s.
                let trusted = claims.config_ref == *git_ref
                    && claims.config_source == claims.checkout_source
                    && self.trusts(&repository, git_ref);
                Some(Caller {
                    scope: own_scope(trusted, git_ref),
                    repository,
                    sha: String::new(),
                    git_ref: git_ref.clone(),
                    may_record: true,
                })
            }
        }
    }

    /// Whether `git_ref` is the repository's default branch or a ref it lists as trusted.
    fn trusts(&self, repository: &Repository, git_ref: &str) -> bool {
        let default = self
            .default_branches
            .get(repository)
            .is_some_and(|branch| git_ref == format!("refs/heads/{branch}"));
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
