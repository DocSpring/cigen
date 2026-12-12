//! Checks each commit flag's `parameter`: the boolean pipeline parameter cigen declares for it,
//! which sets the flag when a pipeline is started with it `true`. The name must be one CircleCI
//! accepts, held by one flag, and not a parameter that cigen or the config declares already.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;
use std::collections::BTreeMap;

/// The pipeline parameters cigen's CircleCI setup declares itself.
const CIGEN_PARAMETERS: &[&str] = &["skip_cache", "cigen_flags_unhonoured"];

/// Whether `name` can name a flag's parameter: a lowercase letter, then lowercase letters,
/// digits or `_`. It goes into the setup job's shell as `<< pipeline.parameters.<name> >>`.
fn valid(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let declared = config
        .circleci
        .as_ref()
        .and_then(|circleci| circleci.get("parameters"))
        .and_then(|parameters| parameters.as_mapping());
    let mut errors = Vec::new();
    let mut owners: BTreeMap<&str, &str> = BTreeMap::new();
    for (name, flag) in &config.flags {
        let Some(parameter) = flag.parameter.as_deref() else {
            continue;
        };
        let error = |message: String, suggestion: &str| {
            ConfigError::new(ErrorCode::InvalidFlag, message)
                .at(&["flags", name, "parameter"])
                .suggest(suggestion)
        };
        if !valid(parameter) {
            errors.push(error(
                format!("flag `{name}`'s parameter `{parameter}` can't name a pipeline parameter"),
                "Name it with lowercase letters, digits and `_`, starting with a letter (`weekly`).",
            ));
            continue;
        }
        let manual = config
            .workflows
            .keys()
            .any(|workflow| parameter == format!("run_{workflow}"));
        if CIGEN_PARAMETERS.contains(&parameter) || manual {
            errors.push(error(
                format!("flag `{name}`'s parameter `{parameter}` is one cigen declares for itself"),
                "Give the flag a parameter of its own.",
            ));
        } else if declared.is_some_and(|declared| declared.contains_key(parameter)) {
            errors.push(error(
                format!(
                    "flag `{name}`'s parameter `{parameter}` is declared under `circleci: {{ parameters }}` too"
                ),
                "Remove it from `circleci: { parameters }`: cigen declares a flag's parameter, as a boolean that defaults to `false`.",
            ));
        }
        if let Some(first) = owners.insert(parameter, name) {
            errors.push(error(
                format!("flags `{first}` and `{name}` have the same parameter `{parameter}`"),
                "Give each flag its own parameter, or keep one flag and list it in both jobs' `run_if_flag`.",
            ));
        }
    }
    errors
}
