//! A workflow's `triggers:`: the events that start it, in a form every provider renders
//! (`config::triggers`). Patterns are GitHub's filter patterns (`cigen_filterpattern`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What starts the workflow. Without it, each provider's default applies (on GitHub Actions,
/// pull requests, pushes to `main` and merge queues).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Triggers {
    /// Pushes to branches these patterns select, in order: `[main, 'release/**', '!release/old']`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushes: Option<Vec<String>>,
    /// Pushes of tags these patterns select, in order: `['v*']`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Pull requests (and merge queues): `true` for any base branch, or patterns the base branch
    /// must match
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_requests: Option<PullRequests>,
    /// Scheduled runs, each with a name and a five-field cron schedule (UTC)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schedules: Vec<Schedule>,
    /// Runs started by hand (GitHub's `workflow_dispatch`)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
}

/// `pull_requests: true`, or the base branches' patterns.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum PullRequests {
    Any(bool),
    Bases(Vec<String>),
}

/// One scheduled run.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    /// The schedule's name: a CircleCI schedule of this name starts the workflow
    pub name: String,
    /// When it runs, as five cron fields in UTC: `"0 3 * * *"`
    pub cron: String,
}
