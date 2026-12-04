use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

use super::step::Step;

/// Definition of a reusable command (CircleCI style)
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct CommandDefinition {
    /// Optional description for the command
    #[serde(default)]
    pub description: Option<String>,

    /// Parameters accepted by the command
    #[serde(default)]
    pub parameters: BTreeMap<String, CommandParameter>,

    /// Steps executed by the command
    #[serde(default)]
    pub steps: Vec<Step>,

    /// Preserve any additional metadata
    #[serde(default, flatten)]
    #[schemars(with = "BTreeMap<String, serde_json::Value>")]
    pub extra: BTreeMap<String, Value>,
}

/// Parameter definition inside a command
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct CommandParameter {
    /// Declared parameter type (string, boolean, integer)
    #[serde(default, rename = "type")]
    pub parameter_type: Option<String>,

    /// Description shown in CircleCI UI
    #[serde(default)]
    pub description: Option<String>,

    /// Default value for the parameter
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub default: Option<Value>,

    /// Preserve any additional metadata or custom fields
    #[serde(default, flatten)]
    #[schemars(with = "serde_json::Map<String, serde_json::Value>")]
    pub extra: Mapping,
}
