use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An HTTP pass-record store (DIRECTION.md, "The protocol"), such as VisualCI's, in place of
/// the GitHub Actions cache. Used by workflows with `skip: planner` on GitHub Actions.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PassStoreConfig {
    /// The store's base URL (`https://…`): the protocol's paths are relative to it
    pub url: String,
    /// Bump it to start over: passes recorded under another generation are never found
    #[serde(default)]
    pub generation: u32,
}
