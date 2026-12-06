//! The events that start a workflow run, and the trigger and cache-scope rules that follow
//! from them.

use anyhow::{Context, Result, bail};
use cigen_filterpattern::Patterns;
use serde_yaml::Value as Yaml;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub enum Event {
    /// A push of `sha` to `branch`.
    Push { branch: String, sha: String },
    /// A push of the tag `tag`, at `sha`: GitHub's `push` event on `refs/tags/<tag>`.
    TagPush { tag: String, sha: String },
    /// A run started by hand (`workflow_dispatch`) on `branch` at `sha`, with the inputs given,
    /// which the run reads as `github.event.inputs` (strings, as GitHub gives them there).
    Dispatch {
        branch: String,
        sha: String,
        inputs: BTreeMap<String, String>,
    },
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
            Event::Push { .. } | Event::TagPush { .. } => "push",
            Event::Dispatch { .. } => "workflow_dispatch",
            Event::PullRequest { .. } => "pull_request",
            Event::MergeGroup { .. } => "merge_group",
            Event::PullRequestTarget { .. } => "pull_request_target",
            Event::OnBranch { name, .. } => name,
        }
    }

    pub fn sha(&self) -> &str {
        match self {
            Event::Push { sha, .. }
            | Event::TagPush { sha, .. }
            | Event::Dispatch { sha, .. }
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
            | Event::Dispatch { branch, .. }
            | Event::OnBranch { branch, .. } => format!("refs/heads/{branch}"),
            Event::TagPush { tag, .. } => format!("refs/tags/{tag}"),
            Event::PullRequest { number, .. } => format!("refs/pull/{number}/merge"),
            Event::MergeGroup { .. } => format!("refs/heads/{}", self.ref_name()),
        }
    }

    /// `github.ref_name`.
    pub(crate) fn ref_name(&self) -> String {
        match self {
            Event::Push { branch, .. }
            | Event::PullRequestTarget { branch, .. }
            | Event::Dispatch { branch, .. }
            | Event::OnBranch { branch, .. } => branch.clone(),
            Event::TagPush { tag, .. } => tag.clone(),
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
        if let Event::TagPush { tag, .. } = self {
            return tag_triggers(filters, tag);
        }
        // A pull request's and a merge group's branch filters match the branch they merge into.
        let branch = match self {
            Event::TagPush { .. } => unreachable!("handled above"),
            Event::Push { branch, .. } => branch,
            Event::PullRequest { base, .. }
            | Event::MergeGroup { base, .. }
            | Event::PullRequestTarget { base, .. } => base,
            Event::Dispatch { .. } | Event::OnBranch { .. } => {
                let name = self.name();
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
            return any_match(patterns, branch, false);
        }
        if let Some(patterns) = filters.get("branches-ignore") {
            return Ok(!any_match(patterns, branch, true)?);
        }
        // A push filter that names only tags never runs for a branch push.
        Ok(!(matches!(self, Event::Push { .. })
            && (filters.contains_key("tags") || filters.contains_key("tags-ignore"))))
    }
}

/// Whether a `push` trigger's filters start a run for a push of `tag`. With only branch filters,
/// a tag push never runs (GitHub: a filter for one kind of ref leaves the other kind out).
fn tag_triggers(filters: &serde_yaml::Mapping, tag: &str) -> Result<bool> {
    if let Some(patterns) = filters.get("tags") {
        return any_match(patterns, tag, false);
    }
    if let Some(patterns) = filters.get("tags-ignore") {
        return Ok(!any_match(patterns, tag, true)?);
    }
    Ok(!(filters.contains_key("branches") || filters.contains_key("branches-ignore")))
}

/// Whether GitHub's branch filter patterns select `branch`: in order, the last that matches
/// decides (`cigen_filterpattern`). In `branches-ignore`, mockci models no `!` pattern.
fn any_match(patterns: &Yaml, branch: &str, ignore: bool) -> Result<bool> {
    let Yaml::Sequence(patterns) = patterns else {
        bail!("branch filters must be a list");
    };
    let patterns = patterns
        .iter()
        .map(|pattern| pattern.as_str().context("branch filters must be strings"))
        .collect::<Result<Vec<_>>>()?;
    if ignore && let Some(pattern) = patterns.iter().find(|p| p.starts_with('!')) {
        bail!("mockci doesn't model a negative pattern in `branches-ignore`: `{pattern}`");
    }
    Ok(Patterns::parse(patterns)?.is_match(branch))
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
    fn negative_branch_patterns_follow_githubs_order() {
        let ordered =
            on("push:\n  branches: ['release/**', '!release/old/**', release/old/keep]\n");
        assert!(push("release/new/1").triggers(&ordered).unwrap());
        assert!(!push("release/old/1").triggers(&ordered).unwrap());
        assert!(push("release/old/keep").triggers(&ordered).unwrap());
        let ignore = on("push:\n  branches-ignore: ['!main']\n");
        let error = push("main").triggers(&ignore).unwrap_err().to_string();
        assert!(error.contains("branches-ignore"), "{error}");
        let only_negative = on("push:\n  branches: ['!main']\n");
        assert!(push("main").triggers(&only_negative).is_err());
    }

    #[test]
    fn a_tag_push_runs_only_where_the_push_trigger_takes_tags() {
        let tag = |name: &str| Event::TagPush {
            tag: name.into(),
            sha: "abc".into(),
        };
        let tags = on("push:\n  tags: ['v*', '!v0*']\n");
        assert!(tag("v1.0").triggers(&tags).unwrap());
        assert!(!tag("v0.9").triggers(&tags).unwrap());
        assert!(
            !push("main").triggers(&tags).unwrap(),
            "tags only: no branch pushes"
        );
        let branches = on("push:\n  branches: [main]\n");
        assert!(
            !tag("v1.0").triggers(&branches).unwrap(),
            "branches only: no tag pushes"
        );
        assert!(tag("v1.0").triggers(&on("push: {}\n")).unwrap());
        assert!(tag("v1.0").triggers(&on("[push]")).unwrap());
        assert_eq!(tag("v1.0").git_ref(), "refs/tags/v1.0");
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
