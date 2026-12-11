//! Commit flags: a literal text in the subject of the commit a pipeline builds (`[run all]`)
//! that makes more of the pipeline run. A flag can make every job run (`effect: rerun`), or be a
//! switch that jobs with `run_if_flag` wait for. A flag's `parameter`, a boolean pipeline
//! parameter, sets it too. No flag can make a job skip or reuse a pass: a commit message is free
//! text from anyone who can push.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One commit flag.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FlagConfig {
    /// The text that sets the flag when the commit's subject contains it, matched literally
    /// and with case (`[run all]`). A flag needs a `subject`, a `parameter` or both
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subject: String,
    /// A boolean pipeline parameter that sets the flag when a pipeline is started with it
    /// `true`, a scheduled one included. cigen declares it, with `false` by default
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter: Option<String>,
    /// What the flag does besides switching on the jobs that wait for it: `rerun` runs every
    /// job, as `skip_cache` does, and still records their passes
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<FlagEffect>,
    /// Whether a pull request from a fork may set the flag. Off by default, so a fork's author
    /// can't make the pipeline run more than its defaults
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forks: bool,
}

/// What a flag does to the whole pipeline.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FlagEffect {
    /// Every job runs, whatever passed before, and records its pass
    Rerun,
}
