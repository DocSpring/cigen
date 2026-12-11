//! Reading a step. The variants are tried in order, as an untagged enum would, except that a
//! step whose `run:` is a command or a mapping is always a run step: if it doesn't parse (an `env` value that's a
//! list, say), that's an error naming what's wrong, never a step passed through unchecked.

use super::placement::ModulePlacement;
use super::step::{RestoreCacheDefinition, RunStep, SaveCacheDefinition, Step, UsesStep};
use serde::de::Error;
use serde::{Deserialize, Deserializer};
use serde_yaml::Value;

#[derive(Deserialize)]
struct RestoreCache {
    restore_cache: RestoreCacheDefinition,
}

#[derive(Deserialize)]
struct SaveCache {
    save_cache: SaveCacheDefinition,
}

impl<'de> Deserialize<'de> for Step {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let Value::Mapping(mapping) = &value else {
            return Ok(Step::Custom(value));
        };
        // `- modules: [ruby]` places the job's modules. Its only key is `modules`, so a CircleCI
        // command named `modules` with parameters can't pass for it, or through as a command.
        if let Some(placement) = mapping.get("modules") {
            if mapping.contains_key("trust_inputs") {
                return Err(D::Error::custom(
                    "`trust_inputs` isn't allowed on a `- modules:` step: cigen writes and reads the steps a \
                     module adds itself; it goes on a `run:` or `uses:` step",
                ));
            }
            if mapping.len() != 1 {
                return Err(D::Error::custom(
                    "a `- modules:` step has no other keys: `- modules: [ruby]` or `- modules: all`",
                ));
            }
            return serde_yaml::from_value::<ModulePlacement>(placement.clone())
                .map(|modules| Step::Modules { modules })
                .map_err(|_| {
                    D::Error::custom(
                        "`- modules:` takes `all` or a list of the job's modules (`- modules: [ruby]`); \
                         a CircleCI command named `modules` needs another name",
                    )
                });
        }
        if let Ok(uses) = serde_yaml::from_value::<UsesStep>(value.clone()) {
            return Ok(Step::Uses(uses));
        }
        // A `run:` that's text or a mapping is a run step; anything else (`run: true`) passes
        // through as it always has.
        if matches!(
            mapping.get("run"),
            Some(Value::String(_) | Value::Mapping(_))
        ) {
            return serde_yaml::from_value::<RunStep>(value)
                .map(Step::Run)
                .map_err(D::Error::custom);
        }
        if let Ok(step) = serde_yaml::from_value::<RestoreCache>(value.clone()) {
            return Ok(Step::RestoreCache {
                restore_cache: step.restore_cache,
            });
        }
        if let Ok(step) = serde_yaml::from_value::<SaveCache>(value.clone()) {
            return Ok(Step::SaveCache {
                save_cache: step.save_cache,
            });
        }
        Ok(Step::Custom(value))
    }
}
