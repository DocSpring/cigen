//! A matrix's `settings:`: entries that give the instances they match settings of their own,
//! such as a commit flag that only the `arm64` instance waits for, or that instance's resource
//! class. Each entry's `for` names keys and values, as an `exclude` entry does.

use super::{Dimensions, MatrixScalar, Row};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// One `settings:` entry.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EntrySettings {
    /// The instances it applies to: each key it names has the value it gives (`{ arch: arm64 }`)
    #[serde(rename = "for")]
    pub matches: Row,
    /// CircleCI only: commit flags those instances wait for, as a job's `run_if_flag`. The other
    /// instances run on every commit
    #[serde(
        default,
        deserialize_with = "crate::schema::job::one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "crate::schema::job::OneOrMany")]
    pub run_if_flag: Vec<String>,
    /// CircleCI job keys for those instances, over the job's own `circleci:` (`resource_class`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<BTreeMap<String, crate::schema::passed_on::PassedOnValue>>")]
    pub circleci: Option<Mapping>,
}

impl EntrySettings {
    /// Whether the instance with these values (key and text) is one this entry is for.
    pub fn applies_to(&self, values: &BTreeMap<String, String>) -> bool {
        self.matches
            .iter()
            .all(|(key, value)| values.get(key).is_some_and(|text| *text == value.text()))
    }
}

/// Reads `settings:` and checks each entry against the matrix's keys and values, and that it's
/// for at least one combination `exclude` leaves in.
pub(super) fn parse(
    value: Value,
    dimensions: &Dimensions,
    exclude: &[Row],
) -> Result<Vec<EntrySettings>, String> {
    let settings: Vec<EntrySettings> = serde_yaml::from_value(value).map_err(|error| {
        format!("`settings` takes a list of entries, each with `for` and the settings it gives (`- {{ for: {{ arch: arm64 }}, run_if_flag: weekly }}`): {error}")
    })?;
    let combinations = combinations(dimensions);
    for entry in &settings {
        check(entry, dimensions)?;
        let applies = combinations.iter().any(|combination| {
            !super::excluded(combination, exclude)
                && entry.matches.iter().all(|(key, value)| {
                    combination
                        .iter()
                        .any(|(known, text)| known == key && *text == value.text())
                })
        });
        if !applies {
            return Err(format!(
                "the `settings` entry for {} is only for combinations `exclude` removes, so it would set nothing",
                describe(&entry.matches)
            ));
        }
    }
    Ok(settings)
}

/// Every combination of the matrix's values, as keys and value texts.
fn combinations(dimensions: &Dimensions) -> Vec<Vec<(String, String)>> {
    let mut combinations = vec![Vec::new()];
    for (key, values) in dimensions {
        combinations = combinations
            .into_iter()
            .flat_map(|combination: Vec<(String, String)>| {
                values.iter().map(move |value| {
                    let mut next = combination.clone();
                    next.push((key.clone(), value.text()));
                    next
                })
            })
            .collect();
    }
    combinations
}

fn check(entry: &EntrySettings, dimensions: &Dimensions) -> Result<(), String> {
    if entry.matches.is_empty() {
        return Err(
            "a `settings` entry's `for` is empty: name the keys and values of the instances it's for (`for: { arch: arm64 }`)"
                .to_string(),
        );
    }
    if entry.run_if_flag.is_empty() && entry.circleci.is_none() {
        return Err(format!(
            "the `settings` entry for {} gives no setting: add `run_if_flag` or `circleci`",
            describe(&entry.matches)
        ));
    }
    for (key, value) in &entry.matches {
        if let MatrixScalar::Float(number) = value {
            return Err(format!(
                "`settings` value {number} for `{key}` is a number with a fraction, which YAML may have shortened (`3.10` reads as 3.1); quote it (`'3.10'`)"
            ));
        }
        let Some(values) = dimensions.get(key) else {
            let keys: Vec<&str> = dimensions.keys().map(String::as_str).collect();
            return Err(format!(
                "a `settings` entry is for `{key}`, which isn't a key of the matrix (its keys: {})",
                keys.join(", ")
            ));
        };
        if !values.iter().any(|known| known.text() == value.text()) {
            let texts: Vec<String> = values.iter().map(MatrixScalar::text).collect();
            return Err(format!(
                "a `settings` entry gives `{key}` the value `{}`, which isn't one of its values ({})",
                value.text(),
                texts.join(", ")
            ));
        }
    }
    Ok(())
}

/// `{ arch: arm64 }`, for messages.
pub fn describe(row: &Row) -> String {
    let pairs: Vec<String> = row
        .iter()
        .map(|(key, value)| format!("{key}: {}", value.text()))
        .collect();
    format!("{{ {} }}", pairs.join(", "))
}
