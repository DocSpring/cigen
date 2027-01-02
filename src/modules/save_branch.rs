//! `save_branch`: the one branch whose runs save a module's cache on GitHub Actions. Every other
//! ref restores what that branch saved and saves nothing. Unset, it's the repository's default
//! branch on GitHub, read from the event (`github.event.repository.default_branch`), and the
//! config's `default_branch` (`main` unless set) on CircleCI, which has no value for it (#1090).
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

/// The ref of the repository's default branch, as `trusted_push` in the GitHub provider reads it.
/// A `schedule` event's payload has no `repository`, so this is `refs/heads/` there.
const DEFAULT_REF: &str = "format('refs/heads/{0}', github.event.repository.default_branch)";

/// The branches whose runs save a cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveBranch {
    /// Unset: the repository's default branch, read from the event on GitHub, and on CircleCI
    /// the config's `default_branch`, which this holds.
    Default(String),
    /// Only this branch saves.
    Branch(String),
    /// Every branch saves (`"*"`).
    Every,
}

impl SaveBranch {
    /// `value` as `save_branch` (`None` when unset, for the config's `default_branch`).
    /// `refuse_every` says why a module refuses `"*"`, if it does.
    pub fn parse(
        value: Option<&str>,
        refuse_every: Option<&str>,
        default_branch: &str,
    ) -> Result<Self> {
        let Some(value) = value else {
            return Ok(Self::Default(default_branch.to_string()));
        };
        if value == EVERY {
            return match refuse_every {
                None => Ok(Self::Every),
                Some(why) => bail!("`save_branch: \"*\"` isn't allowed here: {why}"),
            };
        }
        check_branch(value)?;
        Ok(Self::Branch(value.to_string()))
    }

    /// The value as written, for the job's hash: `null` when unset. The default branch an unset
    /// value takes on CircleCI is in the generated cache steps, which the modules digest covers
    /// too, so changing `default_branch` still reruns the job.
    pub fn resolved(&self) -> serde_json::Value {
        match self {
            Self::Default(_) => serde_json::Value::Null,
            Self::Branch(branch) => serde_json::json!(branch),
            Self::Every => serde_json::json!(EVERY),
        }
    }

    /// The branch CircleCI compares with, or `None` for `"*"`.
    pub fn circleci_branch(&self) -> Option<&str> {
        match self {
            Self::Default(branch) => Some(branch),
            Self::Branch(branch) => Some(branch),
            Self::Every => None,
        }
    }

    /// The GitHub expression that's true on `save_branch`'s ref, or `None` for `"*"`.
    pub fn github_ref(&self) -> Option<String> {
        match self {
            Self::Default(_) => Some(format!("github.ref == {DEFAULT_REF}")),
            Self::Branch(branch) => Some(format!("github.ref == 'refs/heads/{branch}'")),
            Self::Every => None,
        }
    }

    /// The GitHub expression for the runs that may save, for an `if:` or inside `${{ }}`.
    /// Unset, a `schedule` run saves too: it always runs on the default branch, but its payload
    /// has no `repository` to compare with.
    pub fn github_condition(&self) -> String {
        match (self, self.github_ref()) {
            (Self::Default(_), Some(on_ref)) => format!(
                "(github.event_name == 'schedule' || {on_ref}) && {}",
                recording_event()
            ),
            (_, Some(on_ref)) => format!("{on_ref} && {}", recording_event()),
            (_, None) => recording_event(),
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
    fn unset_saves_only_on_the_default_branch() {
        let default = SaveBranch::parse(None, None, "main").unwrap();
        assert_eq!(default, SaveBranch::Default("main".into()));
        assert_eq!(
            default.github_condition(),
            format!(
                "(github.event_name == 'schedule' || github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch)) && {EVENTS}"
            )
        );
        assert_eq!(
            default.github_ref().unwrap(),
            "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)"
        );
        assert_eq!(default.circleci_branch(), Some("main"));
        assert_eq!(default.resolved(), serde_json::Value::Null);
    }

    #[test]
    fn a_branch_saves_only_on_its_own_ref_under_a_trusted_trigger() {
        let branch = SaveBranch::parse(Some("release/1"), None, "main").unwrap();
        assert_eq!(
            branch.github_condition(),
            format!("github.ref == 'refs/heads/release/1' && {EVENTS}")
        );
        assert_eq!(branch.circleci_branch(), Some("release/1"));
        assert_eq!(branch.resolved(), serde_json::json!("release/1"));
        // Set to `main`, it's compared literally, even where the default branch is another.
        assert_eq!(
            SaveBranch::parse(Some("main"), None, "main")
                .unwrap()
                .github_condition(),
            format!("github.ref == 'refs/heads/main' && {EVENTS}")
        );
    }

    #[test]
    fn every_branch_still_needs_a_trusted_trigger() {
        let every = SaveBranch::parse(Some("*"), None, "main").unwrap();
        assert_eq!(every, SaveBranch::Every);
        assert_eq!(every.github_condition(), EVENTS);
        assert_eq!(every.github_ref(), None);
        assert_eq!(every.circleci_branch(), None);
        assert_eq!(every.resolved(), serde_json::json!("*"));
    }

    #[test]
    fn every_branch_is_refused_where_the_module_says_so() {
        let error = SaveBranch::parse(Some("*"), Some("kache saves from one branch"), "main")
            .unwrap_err()
            .to_string();
        assert!(error.contains("kache saves from one branch"), "{error}");
    }

    #[test]
    fn refs_and_shell_syntax_are_refused() {
        for bad in ["refs/heads/main", "/main", "main/", "", "main; true", "a b"] {
            assert!(SaveBranch::parse(Some(bad), None, "main").is_err(), "{bad}");
        }
    }

    #[test]
    fn unset_follows_the_default_branch_on_circleci() {
        let main = SaveBranch::parse(None, None, "main").unwrap();
        assert_eq!(main.circleci_branch(), Some("main"));
        let master = SaveBranch::parse(None, None, "master").unwrap();
        assert_eq!(master.circleci_branch(), Some("master"));
        assert_eq!(master.resolved(), serde_json::Value::Null);
        // On GitHub it's still read from the event.
        assert_eq!(master.github_condition(), main.github_condition());
        // Set to the default branch, it differs: a `schedule` run doesn't save.
        assert_ne!(
            SaveBranch::parse(Some("main"), None, "main")
                .unwrap()
                .resolved(),
            main.resolved()
        );
    }
}
