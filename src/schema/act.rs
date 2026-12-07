//! `act: { node: true }`: what generated GitHub workflows add so they run under `act`, which
//! GitHub's own runners don't need.

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de::Error};

/// Settings for running the generated GitHub workflows locally with `act`.
#[derive(Debug, Clone, Default, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ActConfig {
    /// Give each job that skips, downloads an artifact or uses one of a fixed list of `actions/*`
    /// JavaScript actions (`is_node_action` in the GitHub provider) a step that installs Node, run only under `act`
    /// (`env.ACT`), for a job image without Node. GitHub's runners provide Node to actions
    /// themselves, so it's off by default.
    #[serde(default)]
    pub node: bool,
}

/// `act`'s keys as written, so `act: true` can say what to write instead.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    #[serde(default)]
    node: bool,
}

impl<'de> Deserialize<'de> for ActConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_yaml::Value::deserialize(deserializer)?;
        if let serde_yaml::Value::Bool(set) = value {
            return Err(D::Error::custom(format!(
                "`act` takes settings, not `{set}`: write `act: {{ node: true }}`"
            )));
        }
        let fields = Fields::deserialize(value).map_err(D::Error::custom)?;
        Ok(ActConfig { node: fields.node })
    }
}
