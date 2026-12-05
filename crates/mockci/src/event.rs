//! The events that start a workflow run, and the trigger and cache-scope rules that follow
//! from them.

use crate::expr::Value;
use anyhow::{Context, Result, bail};
use globset::GlobBuilder;
use serde_yaml::Value as Yaml;

#[derive(Debug, Clone)]
pub enum Event {
    /// A push of `sha` to `branch`.
    Push { branch: String, sha: String },
    /// A pull request from `head` into `base`. `sha` is the commit the run checks out: on
    /// GitHub, the merge of head into base.
    PullRequest {
        number: u64,
        head: String,
        base: String,
        sha: String,
    },
    /// A merge queue testing pull request `number`'s merge group for `base`. `sha` is the merge
    /// group's commit, the one `base` moves to when it passes. GitHub runs it on a temporary
    /// branch, `gh-readonly-queue/<base>/pr-<number>-<sha>`.
    MergeGroup {
        number: u64,
        base: String,
        sha: String,
    },
    /// `pull_request_target` for pull request `number`, from `head` (at `head_sha`, perhaps a
    /// fork's commit) into `base`. Since 8 December 2025 GitHub runs it from the repository's
    /// default branch, whatever `base` is: `branch` is that branch and `sha` its latest commit,
    /// which give the workflow file, the ref (and so the cache scope), `GITHUB_SHA` and what
    /// `actions/checkout` checks out by default. The run gets secrets and OIDC tokens even for
    /// a fork's pull request; the pull request's own code runs only if a step checks out
    /// `github.event.pull_request.head.sha`.
    PullRequestTarget {
        number: u64,
        head: String,
        head_sha: String,
        base: String,
        branch: String,
        sha: String,
    },
    /// Any other trigger, named `name`, running the workflow from `branch` at `sha`:
    /// `issue_comment`, `schedule`, `workflow_run` and `repository_dispatch` on the default
    /// branch, `workflow_dispatch` on the branch it was dispatched on. Its ref, and so its cache
    /// scope, is the branch's. (`pull_request_target` without a pull request's details, too.)
    OnBranch {
        name: String,
        branch: String,
        sha: String,
    },
}

impl Event {
    pub fn name(&self) -> &str {
        match self {
            Event::Push { .. } => "push",
            Event::PullRequest { .. } => "pull_request",
            Event::MergeGroup { .. } => "merge_group",
            Event::PullRequestTarget { .. } => "pull_request_target",
            Event::OnBranch { name, .. } => name,
        }
    }

    pub fn sha(&self) -> &str {
        match self {
            Event::Push { sha, .. }
            | Event::PullRequest { sha, .. }
            | Event::MergeGroup { sha, .. }
            | Event::PullRequestTarget { sha, .. }
            | Event::OnBranch { sha, .. } => sha,
        }
    }

    pub fn git_ref(&self) -> String {
        match self {
            Event::Push { branch, .. }
            | Event::PullRequestTarget { branch, .. }
            | Event::OnBranch { branch, .. } => format!("refs/heads/{branch}"),
            Event::PullRequest { number, .. } => format!("refs/pull/{number}/merge"),
            Event::MergeGroup { .. } => format!("refs/heads/{}", self.ref_name()),
        }
    }

    /// `github.ref_name`.
    pub(crate) fn ref_name(&self) -> String {
        match self {
            Event::Push { branch, .. }
            | Event::PullRequestTarget { branch, .. }
            | Event::OnBranch { branch, .. } => branch.clone(),
            Event::PullRequest { number, .. } => format!("{number}/merge"),
            Event::MergeGroup { number, base, sha } => {
                format!("gh-readonly-queue/{base}/pr-{number}-{sha}")
            }
        }
    }

    /// The scopes a cache lookup searches, in order. Saves go to the first. A merge group's
    /// branch is new, so it reads only its own scope and the default branch's: never the pull
    /// request's, and never another merge group's.
    pub fn cache_scopes(&self, default_branch: &str) -> Vec<String> {
        let mut scopes = vec![self.git_ref()];
        if let Event::PullRequest { base, .. } = self {
            scopes.push(format!("refs/heads/{base}"));
        }
        let default = format!("refs/heads/{default_branch}");
        if !scopes.contains(&default) {
            scopes.push(default);
        }
        scopes
    }

    pub fn github_context(
        &self,
        workspace: &str,
        run_id: i64,
        attempt: u32,
        (repository_id, owner_id): (u64, u64),
    ) -> Value {
        let ref_name = self.ref_name();
        let (head_ref, base_ref) = match self {
            Event::Push { .. } | Event::MergeGroup { .. } | Event::OnBranch { .. } => {
                (String::new(), String::new())
            }
            Event::PullRequest { head, base, .. } | Event::PullRequestTarget { head, base, .. } => {
                (head.clone(), base.clone())
            }
        };
        let payload = match self {
            Event::PullRequestTarget {
                number,
                head,
                head_sha,
                base,
                ..
            } => Value::object([
                ("number", Value::Number(*number as f64)),
                (
                    "pull_request",
                    Value::object([
                        ("number", Value::Number(*number as f64)),
                        (
                            "head",
                            Value::object([
                                ("ref", Value::string(head.clone())),
                                ("sha", Value::string(head_sha.clone())),
                            ]),
                        ),
                        (
                            "base",
                            Value::object([("ref", Value::string(base.clone()))]),
                        ),
                    ]),
                ),
            ]),
            _ => Value::object::<&str>([]),
        };
        Value::object([
            ("event_name", Value::string(self.name())),
            ("ref", Value::string(self.git_ref())),
            ("ref_name", Value::string(ref_name)),
            ("head_ref", Value::string(head_ref)),
            ("base_ref", Value::string(base_ref)),
            ("sha", Value::string(self.sha())),
            ("repository", Value::string("mockci/repo")),
            ("repository_id", Value::string(repository_id.to_string())),
            ("repository_owner_id", Value::string(owner_id.to_string())),
            ("workspace", Value::string(workspace)),
            ("run_id", Value::string(run_id.to_string())),
            ("run_number", Value::string(run_id.to_string())),
            ("run_attempt", Value::string(attempt.to_string())),
            ("event", payload),
        ])
    }

    /// Whether a workflow's `on:` starts a run for this event.
    pub fn triggers(&self, on: &Yaml) -> Result<bool> {
        let filters = match on {
            Yaml::String(name) => return Ok(name == self.name()),
            Yaml::Sequence(names) => {
                return Ok(names.iter().any(|name| name.as_str() == Some(self.name())));
            }
            Yaml::Mapping(map) => match map.get(self.name()) {
                None => return Ok(false),
                Some(filters) => filters,
            },
            other => bail!("`on:` must be a string, list or mapping, found {other:?}"),
        };
        let Yaml::Mapping(filters) = filters else {
            return Ok(true);
        };
        for key in filters.keys().filter_map(Yaml::as_str) {
            if key.starts_with("paths") {
                bail!("mockci doesn't support `{key}` trigger filters yet");
            }
        }
        // A pull request's and a merge group's branch filters match the branch they merge into.
        let branch = match self {
            Event::Push { branch, .. } => branch,
            Event::PullRequest { base, .. }
            | Event::MergeGroup { base, .. }
            | Event::PullRequestTarget { base, .. } => base,
            Event::OnBranch { name, .. } => {
                // Their filters (`types`, `inputs`, `workflows`, `cron`) don't decide anything
                // mockci models; branch filters mean different things for each.
                if filters
                    .keys()
                    .any(|key| key.as_str().is_some_and(|k| k.starts_with("branches")))
                {
                    bail!("mockci doesn't model branch filters on `{name}` yet");
                }
                return Ok(true);
            }
        };
        if let Some(patterns) = filters.get("branches") {
            return any_match(patterns, branch);
        }
        if let Some(patterns) = filters.get("branches-ignore") {
            return Ok(!any_match(patterns, branch)?);
        }
        // A push filter that names only tags never runs for a branch push.
        Ok(!(matches!(self, Event::Push { .. })
            && (filters.contains_key("tags") || filters.contains_key("tags-ignore"))))
    }
}

/// GitHub's branch filter globs: `*` stops at `/`, `**` doesn't.
fn any_match(patterns: &Yaml, branch: &str) -> Result<bool> {
    let Yaml::Sequence(patterns) = patterns else {
        bail!("branch filters must be a list");
    };
    for pattern in patterns {
        let pattern = pattern.as_str().context("branch filters must be strings")?;
        if pattern.starts_with('!') {
            bail!("mockci doesn't support negated branch patterns yet: `{pattern}`");
        }
        let glob = GlobBuilder::new(pattern).literal_separator(true).build()?;
        if glob.compile_matcher().is_match(branch) {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(text: &str) -> Yaml {
        serde_yaml::from_str(text).unwrap()
    }

    fn push(branch: &str) -> Event {
        Event::Push {
            branch: branch.into(),
            sha: "abc".into(),
        }
    }

    #[test]
    fn branch_filters_select_pushes() {
        let on = on("push:\n  branches: [main, 'release/*']\npull_request: {}\n");
        assert!(push("main").triggers(&on).unwrap());
        assert!(push("release/1").triggers(&on).unwrap());
        assert!(!push("release/1/x").triggers(&on).unwrap());
        assert!(!push("feature").triggers(&on).unwrap());
    }

    #[test]
    fn pull_requests_search_head_then_base_then_default() {
        let event = Event::PullRequest {
            number: 7,
            head: "f".into(),
            base: "dev".into(),
            sha: "a".into(),
        };
        assert_eq!(
            event.cache_scopes("main"),
            ["refs/pull/7/merge", "refs/heads/dev", "refs/heads/main"]
        );
    }

    #[test]
    fn a_merge_group_searches_its_own_branch_then_the_default() {
        let event = Event::MergeGroup {
            number: 7,
            base: "main".into(),
            sha: "abc".into(),
        };
        assert_eq!(
            event.cache_scopes("main"),
            [
                "refs/heads/gh-readonly-queue/main/pr-7-abc",
                "refs/heads/main"
            ]
        );
        assert!(event.triggers(&on("merge_group: {}\n")).unwrap());
        assert!(!event.triggers(&on("pull_request: {}\npush: {}\n")).unwrap());
        assert!(
            event
                .triggers(&on("merge_group:\n  branches: [main]\n"))
                .unwrap()
        );
    }

    #[test]
    fn another_trigger_runs_on_its_branch_and_saves_to_its_scope() {
        let event = Event::OnBranch {
            name: "issue_comment".into(),
            branch: "main".into(),
            sha: "abc".into(),
        };
        assert_eq!(event.name(), "issue_comment");
        assert_eq!(event.cache_scopes("main"), ["refs/heads/main"]);
        assert!(
            event
                .triggers(&on("issue_comment:\n  types: [created]\n"))
                .unwrap()
        );
        assert!(event.triggers(&on("[push, issue_comment]")).unwrap());
        assert!(!event.triggers(&on("push: {}\n")).unwrap());
    }
}
