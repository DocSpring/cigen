//! A composite action's `inputs` context: each input's `with:` value, else its `default`, else
//! empty, as GitHub's runner gives them.

use anyhow::{Result, bail};
use serde_yaml::Value as Yaml;
use std::collections::BTreeMap;

/// The inputs `action` gets from `with`. An input it doesn't declare is an error: GitHub only
/// warns ("Unexpected input(s)"), and the action never sees it, which is almost always a bug.
pub(super) fn resolve(
    uses: &str,
    action: &Yaml,
    with: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>> {
    let declared = match action.get("inputs") {
        Some(Yaml::Mapping(declared)) => declared.clone(),
        None | Some(Yaml::Null) => Default::default(),
        Some(_) => bail!("`uses: {uses}`: the action's `inputs` must be a mapping"),
    };
    let mut inputs = BTreeMap::new();
    for (name, input) in &declared {
        let Some(name) = name.as_str() else {
            bail!("`uses: {uses}`: an input's name must be a string");
        };
        let default = match input.get("default") {
            Some(Yaml::String(text)) => text.clone(),
            Some(Yaml::Bool(flag)) => flag.to_string(),
            Some(Yaml::Number(number)) => number.to_string(),
            _ => String::new(),
        };
        inputs.insert(name.to_string(), default);
    }
    for (name, value) in with {
        if !inputs.contains_key(name) {
            bail!("`uses: {uses}`: the action has no input `{name}`");
        }
        inputs.insert(name.clone(), value.clone());
    }
    Ok(inputs)
}
