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
}

impl Event {
    pub fn name(&self) -> &'static str {
        match self {
            Event::Push { .. } => "push",
            Event::PullRequest { .. } => "pull_request",
        }
    }

    pub fn sha(&self) -> &str {
        match self {
            Event::Push { sha, .. } | Event::PullRequest { sha, .. } => sha,
        }
    }

    pub fn git_ref(&self) -> String {
        match self {
            Event::Push { branch, .. } => format!("refs/heads/{branch}"),
            Event::PullRequest { number, .. } => format!("refs/pull/{number}/merge"),
        }
    }

    /// The scopes a cache lookup searches, in order. Saves go to the first.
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

    pub fn github_context(&self, workspace: &str, run_id: i64) -> Value {
        let (ref_name, head_ref, base_ref) = match self {
            Event::Push { branch, .. } => (branch.clone(), String::new(), String::new()),
            Event::PullRequest {
                number, head, base, ..
            } => (format!("{number}/merge"), head.clone(), base.clone()),
        };
        Value::object([
            ("event_name", Value::string(self.name())),
            ("ref", Value::string(self.git_ref())),
            ("ref_name", Value::string(ref_name)),
            ("head_ref", Value::string(head_ref)),
            ("base_ref", Value::string(base_ref)),
            ("sha", Value::string(self.sha())),
            ("repository", Value::string("mockci/repo")),
            ("workspace", Value::string(workspace)),
            ("run_id", Value::string(run_id.to_string())),
            ("run_number", Value::string(run_id.to_string())),
            ("run_attempt", Value::string("1")),
            ("event", Value::object::<&str>([])),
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
        let branch = match self {
            Event::Push { branch, .. } => branch,
            Event::PullRequest { base, .. } => base,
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
}
