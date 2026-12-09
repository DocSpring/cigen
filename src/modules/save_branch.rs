//! `save_branch`: the one branch whose runs save a module's cache on GitHub Actions. Every other
//! ref restores what that branch saved and saves nothing.
//!
//! A repository's GitHub cache holds 10 GB, and a pull request's entries count towards it even
//! though only that pull request can restore them. Saved from every ref, pull requests that each
//! change a lockfile evict the default branch's entries, which every other run restores from.
//! `"*"` keeps the old rule (every ref saves) where a module allows it.
//!
//! On every branch, a save also needs a trigger that runs its own ref's code
//! (`cigen::github_events`).
use super::shell::check_token;
use crate::github_events::recording_event;
use anyhow::{Result, bail};

/// The value that lets every branch save.
pub const EVERY: &str = "*";

/// The branch `save_branch` names unless it's set.
pub fn default() -> String {
    "main".to_string()
}

/// The branches whose runs save a cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveBranch {
    /// Only this branch saves.
    Branch(String),
    /// Every branch saves (`"*"`).
    Every,
}

impl SaveBranch {
    /// `value` as `save_branch`. `refuse_every` says why a module refuses `"*"`, if it does.
    pub fn parse(value: &str, refuse_every: Option<&str>) -> Result<Self> {
        if value == EVERY {
            return match refuse_every {
                None => Ok(Self::Every),
                Some(why) => bail!("`save_branch: \"*\"` isn't allowed here: {why}"),
            };
        }
        check_branch(value)?;
        Ok(Self::Branch(value.to_string()))
    }

    /// The value as written, for the job's hash.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Branch(branch) => branch,
            Self::Every => EVERY,
        }
    }

    /// The GitHub expression for the runs that may save, for an `if:` or inside `${{ }}`.
    pub fn github_condition(&self) -> String {
        match self {
            Self::Branch(branch) => format!(
                "github.ref == 'refs/heads/{branch}' && {}",
                recording_event()
            ),
            Self::Every => recording_event(),
        }
    }
}

/// A branch name for `save_branch`. It's compared with `refs/heads/<save_branch>`, so a ref
/// there would never match: the module would never save, and nothing would say so.
pub fn check_branch(value: &str) -> Result<()> {
    check_token("save_branch", value, "/")?;
    if value.starts_with("refs/") || value.starts_with('/') || value.ends_with('/') {
        bail!(
            "`save_branch: {value}` must be a branch name, such as `main` or `release/1`, without `refs/heads/` or a leading or trailing `/`"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENTS: &str = "(github.event_name == 'push' || github.event_name == 'pull_request' || github.event_name == 'merge_group' || github.event_name == 'workflow_dispatch' || github.event_name == 'schedule')";

    #[test]
    fn a_branch_saves_only_on_its_own_ref_under_a_trusted_trigger() {
        let branch = SaveBranch::parse("release/1", None).unwrap();
        assert_eq!(
            branch.github_condition(),
            format!("github.ref == 'refs/heads/release/1' && {EVENTS}")
        );
        assert_eq!(branch.as_str(), "release/1");
    }

    #[test]
    fn every_branch_still_needs_a_trusted_trigger() {
        let every = SaveBranch::parse("*", None).unwrap();
        assert_eq!(every, SaveBranch::Every);
        assert_eq!(every.github_condition(), EVENTS);
        assert_eq!(every.as_str(), "*");
    }

    #[test]
    fn every_branch_is_refused_where_the_module_says_so() {
        let error = SaveBranch::parse("*", Some("kache saves from one branch"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("kache saves from one branch"), "{error}");
    }

    #[test]
    fn refs_and_shell_syntax_are_refused() {
        for bad in ["refs/heads/main", "/main", "main/", "", "main; true", "a b"] {
            assert!(SaveBranch::parse(bad, None).is_err(), "{bad}");
        }
    }
}
