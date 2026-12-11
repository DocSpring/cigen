//! A job's `matrix:`: keys with lists of values, whose every combination is an instance, less
//! the combinations its `exclude` entries match (#457), with `settings` for some of them; or a
//! list of entries.

use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::collections::BTreeMap;

mod settings;
pub use settings::{EntrySettings, describe as describe_row};

/// One matrix entry, or one `exclude` entry: keys and their values.
pub type Row = BTreeMap<String, MatrixScalar>;

/// A matrix's keys and the values each takes.
pub type Dimensions = BTreeMap<String, Vec<MatrixScalar>>;

/// Matrix configuration
#[derive(Debug, Clone, Serialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum JobMatrix {
    /// Standard Cartesian dimensions: { key: [v1, v2] }
    Dimensions(BTreeMap<String, Vec<MatrixScalar>>),
    /// Explicit rows: [ { key: v1 }, { key: v2 } ]
    Explicit(Vec<Row>),
    /// Dimensions less the combinations an `exclude` entry matches: every key it names has the
    /// value it gives, compared by the value's text exactly (case and kind included). `settings`
    /// entries give the instances they match settings of their own
    Filtered {
        #[serde(flatten)]
        dimensions: BTreeMap<String, Vec<MatrixScalar>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        exclude: Vec<Row>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        settings: Vec<EntrySettings>,
    },
}

impl JobMatrix {
    /// The keys and their values, and the `exclude` entries, for a matrix of dimensions.
    pub fn dimensions(&self) -> Option<(&Dimensions, &[Row])> {
        match self {
            Self::Dimensions(dimensions) => Some((dimensions, &[])),
            Self::Filtered {
                dimensions,
                exclude,
                ..
            } => Some((dimensions, exclude)),
            Self::Explicit(_) => None,
        }
    }

    /// The `settings` entries, for a matrix of dimensions that has them.
    pub fn settings(&self) -> &[EntrySettings] {
        match self {
            Self::Filtered { settings, .. } => settings,
            _ => &[],
        }
    }

    /// Whether an `exclude` entry matches `combination`, given as keys and value texts.
    pub fn excludes(&self, combination: &[(String, String)]) -> bool {
        self.dimensions()
            .is_some_and(|(_, exclude)| excluded(combination, exclude))
    }
}

impl<'de> Deserialize<'de> for JobMatrix {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        parse(Value::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

fn parse(value: Value) -> Result<JobMatrix, String> {
    let map = match value {
        Value::Sequence(_) => {
            return serde_yaml::from_value(value)
                .map(JobMatrix::Explicit)
                .map_err(|error| {
                    format!("each entry of a `matrix:` list maps keys to values (`- {{ os: linux }}`): {error}")
                });
        }
        Value::Mapping(map) => map,
        _ => {
            return Err(
                "`matrix:` takes keys with lists of values (`ruby: ['3.3', '3.4']`), or a list of entries"
                    .to_string(),
            );
        }
    };
    let mut dimensions = BTreeMap::new();
    let mut exclude: Option<Vec<Row>> = None;
    let mut settings: Option<Value> = None;
    for (key, value) in map {
        let Value::String(key) = key else {
            return Err(format!("a `matrix:` key must be text, not {key:?}"));
        };
        match key.as_str() {
            "exclude" => {
                exclude = Some(serde_yaml::from_value(value).map_err(|error| {
                    format!("`exclude` takes a list of entries, each mapping matrix keys to values (`- {{ store: postgres }}`): {error}")
                })?);
            }
            "settings" => settings = Some(value),
            "include" => {
                return Err(
                    "`include` isn't supported in a cigen `matrix:`: list every combination as an entry instead (`matrix: [{ os: linux, ruby: '3.4' }, …]`), use `exclude` to drop combinations, or split the job"
                        .to_string(),
                );
            }
            _ => {
                let values: Vec<MatrixScalar> = serde_yaml::from_value(value).map_err(|_| {
                    format!("matrix key `{key}` takes a list of values (`{key}: [a, b]`)")
                })?;
                dimensions.insert(key, values);
            }
        }
    }
    if exclude.is_none() && settings.is_none() {
        return Ok(JobMatrix::Dimensions(dimensions));
    }
    let exclude = exclude.unwrap_or_default();
    for entry in &exclude {
        check_excluded(entry, &dimensions)?;
    }
    let settings = match settings {
        Some(value) => settings::parse(value, &dimensions, &exclude)?,
        None => Vec::new(),
    };
    Ok(JobMatrix::Filtered {
        dimensions,
        exclude,
        settings,
    })
}

/// An `exclude` entry must name at least one key, and only keys and values the matrix has: a
/// misspelt one would exclude nothing.
fn check_excluded(entry: &Row, dimensions: &Dimensions) -> Result<(), String> {
    if entry.is_empty() {
        return Err(
            "an `exclude` entry is empty, which would exclude every combination".to_string(),
        );
    }
    for (key, value) in entry {
        // As in a matrix value: YAML reads `1.10` as 1.1, which would match `'1.1'` (#487 review).
        if let MatrixScalar::Float(number) = value {
            return Err(format!(
                "`exclude` value {number} for `{key}` is a number with a fraction, which YAML may have shortened (`3.10` reads as 3.1); quote it (`'3.10'`)"
            ));
        }
        let Some(values) = dimensions.get(key) else {
            let keys: Vec<&str> = dimensions.keys().map(String::as_str).collect();
            return Err(format!(
                "`exclude` names `{key}`, which isn't a key of the matrix (its keys: {})",
                keys.join(", ")
            ));
        };
        if values.is_empty() {
            return Err(format!("matrix key `{key}` has no values"));
        }
        if !values.iter().any(|known| known.text() == value.text()) {
            let texts: Vec<String> = values.iter().map(MatrixScalar::text).collect();
            return Err(format!(
                "`exclude` gives `{key}` the value `{}`, which isn't one of its values ({})",
                value.text(),
                texts.join(", ")
            ));
        }
    }
    Ok(())
}

/// Whether `combination` (key and value text) is one an `exclude` entry matches: each of its
/// keys has its value, by text (`'true'` matches `true`), unlike GitHub, which ignores case.
pub(super) fn excluded(combination: &[(String, String)], exclude: &[Row]) -> bool {
    exclude.iter().any(|entry| {
        entry.iter().all(|(key, value)| {
            combination
                .iter()
                .any(|(known, text)| known == key && *text == value.text())
        })
    })
}

/// One matrix value: a string, a boolean or a number, kept as written so an expression compares
/// it as a provider matrix would (`!matrix.experimental` with `false` is true).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(untagged)]
pub enum MatrixScalar {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

impl MatrixScalar {
    /// The value as text, as it goes into job names, steps and `cigen hash --matrix`.
    pub fn text(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Int(value) => value.to_string(),
            Self::Float(value) => value.to_string(),
            Self::Text(value) => value.clone(),
        }
    }

    /// The value as an expression literal: a string quoted (`'it''s'`), anything else bare.
    pub fn literal(&self) -> String {
        match self {
            Self::Text(value) => format!("'{}'", value.replace('\'', "''")),
            other => other.text(),
        }
    }
}

impl From<&str> for MatrixScalar {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}
