//! A job's `when_skipped:` (#545): steps that run in the job's place when its skip flow skips it,
//! for a job that reports to an outside service expecting one report per commit (a visual-testing
//! build, a deploy preview). They run with the job's runner, image, `env` and secrets, never record
//! a pass and aren't in the job's hash.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::step::Step;

/// The stand-in for a job its skip flow skips.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WhenSkipped {
    /// Check the repository out first. Off by default: most stand-ins only post a status.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checkout: bool,
    /// The steps, as a job's steps are written
    pub steps: Vec<Step>,
}
