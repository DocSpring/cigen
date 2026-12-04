//! One entry of a job's `modules:` list: a module's name, or a one-key map from the name to its
//! parameters (`- rust` or `- rust: { components: [clippy] }`).
use serde::de::{self, Deserializer};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModuleUse {
    pub name: String,
    pub params: Mapping,
}

const SHAPE: &str =
    "a module is a name (`- rust`) or a name with parameters (`- rust: { components: [clippy] }`)";

impl<'de> Deserialize<'de> for ModuleUse {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::String(name) => Ok(Self {
                name,
                params: Mapping::new(),
            }),
            Value::Mapping(map) if map.len() == 1 => {
                let (key, value) = map.into_iter().next().expect("one entry");
                let Value::String(name) = key else {
                    return Err(de::Error::custom(SHAPE));
                };
                let params = match value {
                    Value::Null => Mapping::new(),
                    Value::Mapping(params) => params,
                    _ => {
                        return Err(de::Error::custom(format!(
                            "module `{name}`: its parameters must be a map; {SHAPE}"
                        )));
                    }
                };
                Ok(Self { name, params })
            }
            _ => Err(de::Error::custom(SHAPE)),
        }
    }
}

impl Serialize for ModuleUse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.params.is_empty() {
            return serializer.serialize_str(&self.name);
        }
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(&self.name, &self.params)?;
        map.end()
    }
}

/// The schema lists every registered module and its parameters, so editors and agents can
/// complete them. Parameter types are checked by the module itself.
impl schemars::JsonSchema for ModuleUse {
    fn schema_name() -> Cow<'static, str> {
        "ModuleUse".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let registry = crate::modules::REGISTRY;
        let names: Vec<&str> = registry.iter().map(|spec| spec.name).collect();
        let mut modules = serde_json::Map::new();
        for spec in registry {
            let parameters: serde_json::Map<String, serde_json::Value> = spec
                .parameters
                .iter()
                .map(|parameter| {
                    let description =
                        format!("{} (default: {})", parameter.meaning, parameter.default);
                    (
                        parameter.name.to_string(),
                        serde_json::json!({ "description": description }),
                    )
                })
                .collect();
            modules.insert(
                spec.name.to_string(),
                serde_json::json!({
                    "description": spec.summary,
                    "type": ["object", "null"],
                    "properties": parameters,
                    "additionalProperties": false,
                }),
            );
        }
        schemars::json_schema!({
            "description": "A module: its name, or a one-key map from its name to its parameters",
            "oneOf": [
                { "type": "string", "enum": names },
                {
                    "type": "object",
                    "properties": modules,
                    "additionalProperties": false,
                    "minProperties": 1,
                    "maxProperties": 1,
                },
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_or_a_name_with_parameters() {
        let uses: Vec<ModuleUse> =
            serde_yaml::from_str("- rust\n- node: { path: docs }\n- ruby:\n").unwrap();
        assert_eq!(uses[0].name, "rust");
        assert!(uses[0].params.is_empty());
        assert_eq!(uses[1].name, "node");
        assert_eq!(uses[1].params.get("path"), Some(&Value::from("docs")));
        assert_eq!(uses[2].name, "ruby");
    }

    #[test]
    fn other_shapes_say_what_to_write() {
        for text in ["- 3", "- { rust: {}, node: {} }", "- rust: clippy"] {
            let error = serde_yaml::from_str::<Vec<ModuleUse>>(text).unwrap_err();
            assert!(error.to_string().contains("- rust"), "{text}: {error}");
        }
    }

    #[test]
    fn serializes_back_to_the_written_shape() {
        let uses: Vec<ModuleUse> =
            serde_yaml::from_str("- rust\n- node: { path: docs }\n").unwrap();
        let json = serde_json::to_string(&uses).unwrap();
        assert_eq!(json, r#"["rust",{"node":{"path":"docs"}}]"#);
    }
}
