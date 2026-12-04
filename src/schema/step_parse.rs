//! Reading a step. The variants are tried in order, as an untagged enum would, except that a
//! step whose `run:` is a command or a mapping is always a run step: if it doesn't parse (an `env` value that's a
//! list, say), that's an error naming what's wrong, never a step passed through unchecked.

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
