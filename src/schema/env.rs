//! `env` maps. GitHub Actions accepts numbers and booleans as values (`RUST_BACKTRACE: 1`,
//! `CI: true`); each is kept as the text it reads as, so the generated config passes it on
//! unchanged. Anything else is an error that names its key.

use schemars::JsonSchema;
use serde::de::Error;
use serde::{Deserialize, Deserializer};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// An `env` value as the schema allows it: text, a number or a boolean.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum EnvValue {
    Text(String),
    Number(f64),
    Boolean(bool),
}

/// Deserializes an `env` map, turning numbers and booleans into their text.
pub fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    let raw = BTreeMap::<String, Value>::deserialize(deserializer)?;
    raw.into_iter()
        .map(|(key, value)| {
            let text = match value {
                Value::String(text) => text,
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                other => {
                    let kind = match other {
                        Value::Null => "empty",
                        Value::Sequence(_) => "a list",
                        Value::Mapping(_) => "a mapping",
                        _ => "a tagged value",
                    };
                    return Err(D::Error::custom(format!(
                        "`env.{key}` is {kind}; an env value is text, a number or a boolean \
                         (write `''` for an empty value)"
                    )));
                }
            };
            Ok((key, text))
        })
        .collect()
}
