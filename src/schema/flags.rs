//! Commit flags: a literal text in the subject of the commit a pipeline builds (`[run all]`)
//! that makes more of the pipeline run. A flag can make every job run (`effect: rerun`), or be a
//! switch that jobs with `run_if_flag` wait for, or pick one of two values that jobs read as
//! `${{ flags.<name> }}` (a variant). No flag can make a job skip or reuse a pass: a commit
//! message is free text from anyone who can push.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One commit flag.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FlagConfig {
    /// The text that sets the flag when the commit's subject contains it, matched literally
    /// and with case (`[run all]`)
    pub subject: String,
    /// What the flag does besides switching on the jobs that wait for it: `rerun` runs every
    /// job, as `skip_cache` does, and still records their passes
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<FlagEffect>,
    /// Whether a pull request from a fork may set the flag. Off by default, so a fork's author
    /// can't make the pipeline run more than its defaults
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forks: bool,
    /// A variant's two values (`[home, cloud]`): jobs read the flag's value as
    /// `${{ flags.<name> }}`, which is `default` unless the commit sets the flag, and then the
    /// other value. The value goes into the hash of every job that reads it
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    /// The value of a variant (`values`) when the commit doesn't set the flag
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

impl FlagConfig {
    /// A variant's value: `default`, or the other value when the commit sets the flag. `None`
    /// for a flag without `values`.
    pub fn value(&self, set: bool) -> Option<&str> {
        let default = self.default.as_deref()?;
        if !set {
            return Some(default);
        }
        self.values
            .iter()
            .map(String::as_str)
            .find(|value| *value != default)
    }
}

/// What a flag does to the whole pipeline.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FlagEffect {
    /// Every job runs, whatever passed before, and records its pass
    Rerun,
}
