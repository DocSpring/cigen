//! A step's action and its `with:` inputs, read as GitHub reads them (#668). GitHub resolves an
//! action's owner and repository whatever their case (`Docker/Build-Push-Action@v7` is
//! `docker/build-push-action`), and matches `with:` keys to the action's inputs whatever theirs
//! (`Build-Contexts:` sets `build-contexts`). The ref after `@` is left as written. Every reader
//! of a step's action or inputs goes through here, so a capitalised name is never missed.

use std::collections::BTreeMap;

/// The action `uses` names, without its ref: the owner, repository and any path below it,
/// lowercased, with no trailing slash. A local action (`./x`) is lowercased too, so compare it
/// only with a name in lower case.
pub fn action(uses: &str) -> String {
    (uses.trim().split('@').next().unwrap_or_default())
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// Whether `uses` names the action `name` (lowercase, no ref), at any ref.
pub fn is_action(uses: &str, name: &str) -> bool {
    action(uses) == name
}

/// `with`'s inputs keyed by their names lowercased, as GitHub matches them to the action's. Two
/// keys that differ only in case set one input, and which one wins isn't a rule cigen relies on:
/// that's an error naming them.
pub fn lowercased<'a, V: 'a>(
    with: impl IntoIterator<Item = (&'a str, &'a V)>,
) -> Result<BTreeMap<String, &'a V>, String> {
    let mut found: BTreeMap<String, (&str, &V)> = BTreeMap::new();
    for (key, value) in with {
        let lower = key.to_ascii_lowercase();
        if let Some((earlier, _)) = found.get(&lower) {
            return Err(format!(
                "`with:` sets `{earlier}` and `{key}`, one input in two cases"
            ));
        }
        found.insert(lower, (key, value));
    }
    Ok(found
        .into_iter()
        .map(|(key, (_, value))| (key, value))
        .collect())
}

/// A JSON step's `with:` ([`lowercased`]): empty when there's none or it isn't a mapping.
pub fn json_inputs(
    with: Option<&serde_json::Value>,
) -> Result<BTreeMap<String, &serde_json::Value>, String> {
    let entries = (with
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flatten())
    .map(|(key, value)| (key.as_str(), value));
    lowercased(entries)
}

/// A YAML step's `with:` ([`lowercased`]): empty when there's none or it isn't a mapping; a
/// key that isn't a string is left out.
pub fn yaml_inputs(
    with: Option<&serde_yaml::Value>,
) -> Result<BTreeMap<String, &serde_yaml::Value>, String> {
    let entries = (with
        .and_then(serde_yaml::Value::as_mapping)
        .into_iter()
        .flatten())
    .filter_map(|(key, value)| Some((key.as_str()?, value)));
    lowercased(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_actions_owner_and_repository_match_whatever_their_case() {
        for uses in [
            "docker/build-push-action@v7",
            "Docker/Build-Push-Action@v7",
            " DOCKER/build-push-action@abc123 ",
            "docker/build-push-action",
        ] {
            assert!(is_action(uses, "docker/build-push-action"), "{uses}");
        }
        assert_eq!(action("Actions/Cache/Restore@v4"), "actions/cache/restore");
        assert!(!is_action(
            "docker/build-push-action-x@v7",
            "docker/build-push-action"
        ));
    }

    #[test]
    fn with_keys_are_read_lowercased() {
        let with = json!({"Build-Contexts": "extra=./other", "context": "."});
        let inputs = json_inputs(Some(&with)).unwrap();
        assert_eq!(inputs.get("build-contexts"), Some(&&json!("extra=./other")));
        assert_eq!(inputs.get("context"), Some(&&json!(".")));
        assert!(json_inputs(None).unwrap().is_empty());
        assert!(
            json_inputs(Some(&json!("${{ inputs }}")))
                .unwrap()
                .is_empty()
        );
        let yaml: serde_yaml::Value = serde_yaml::from_str("Run_Install: true").unwrap();
        assert!(
            yaml_inputs(Some(&yaml))
                .unwrap()
                .contains_key("run_install")
        );
    }

    #[test]
    fn one_input_in_two_cases_is_an_error() {
        let with = json!({"context": "a", "Context": "b"});
        let error = json_inputs(Some(&with)).unwrap_err();
        assert!(
            error.contains("`Context`") && error.contains("`context`"),
            "{error}"
        );
    }
}
