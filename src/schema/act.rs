//! `act: { node: true }`: what generated GitHub workflows add so they run under `act`, which
//! GitHub's own runners don't need.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Settings for running the generated GitHub workflows locally with `act`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ActConfig {
    /// Give each job whose actions need Node a step that installs it, run only under `act`
    /// (`env.ACT`), for a job image without Node. GitHub's runners provide Node to actions
    /// themselves, so it's off by default.
    #[serde(default)]
    pub node: bool,
}
