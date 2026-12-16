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

/// A job's `triggers:`: the pipelines of its workflow it runs in, in the workflow's own terms
/// (#827). A kind of pipeline it doesn't name (pushes, tags, pull requests, schedules, manual
/// runs) leaves the job out of every pipeline of that kind; one it names runs it where both the
/// workflow's triggers and these take the pipeline. On CircleCI a left-out job isn't in the
/// pipeline at all. On GitHub Actions (#833) the triggers start the job's `if:`, so it skips,
/// and the jobs after it and the gate count the skip as explained.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct JobTriggers {
    /// Pushes to branches these patterns select, in order, as the workflow's `pushes` reads them:
    /// `['**', '!main']`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushes: Option<Vec<String>>,
    /// Pushes of tags these patterns select, in order: `['v*']`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Pull requests: `true` for any the workflow runs on, or base-branch patterns
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_requests: Option<PullRequests>,
    /// The workflow's schedules the job runs in, by name: `[nightly]`
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schedules: Vec<String>,
    /// Whether the job runs when the workflow is started by hand
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual: bool,
}
