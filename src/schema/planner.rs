//! `planner:`, the settings of the jobs cigen adds to a `skip: planner` workflow: the planner
//! (`cigen_plan`) and the gate (`cigen_gate`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;

/// The runner GitHub gives the planner and the gate when nothing says otherwise.
pub const DEFAULT_PLANNER_RUNNER: &str = "ubuntu-latest";

/// The planner's and the gate's settings, at the top level (every workflow) or on a workflow.
/// Each key a workflow's own `planner:` sets wins over the top level's; a key it leaves out comes
/// from the top level, else its default.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlannerConfig {
    /// The runner both the planner and the gate run on, as GitHub's `runs-on` takes it: one
    /// label (`ubuntu-24.04-arm`, a larger or third-party runner's) or a list of labels a
    /// self-hosted runner must all have (`[self-hosted, linux]`). A Linux runner; the default is
    /// `ubuntu-latest`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "not_null"
    )]
    #[schemars(with = "RunnerLabels", extend("default" = DEFAULT_PLANNER_RUNNER))]
    pub runs_on: Option<RunnerLabels>,
    /// How the planner checks the repository out: `full` (the default), or `sparse`, only the
    /// config's folder, `.cigen/` and `.github/cigen/` (`.circleci/` for CircleCI's setup job,
    /// which only the top-level `planner:` sets) with the root's files, as a blobless partial
    /// clone. cigen then reads every other file it hashes from git, fetching its blob, so the
    /// hashes are a full checkout's. Worth it for a repository whose full checkout takes longer
    /// than a few seconds: each fetch costs a round trip.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "not_null"
    )]
    #[schemars(with = "PlannerCheckout", extend("default" = "full"))]
    pub checkout: Option<PlannerCheckout>,
    /// On a workflow only: the name the gate reports its check under (GitHub's job `name:`), such
    /// as the name of the required check the gate replaces, so branch protection needs no change.
    /// The job's id stays `cigen_gate` (`cigen_gate_<workflow>` beside other planned workflows).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "not_null"
    )]
    #[schemars(with = "String")]
    pub gate_name: Option<String>,
}

/// A key that's present has a value: `runs_on:` with nothing after it is a mistake, not the
/// default (leave the key out for that).
fn not_null<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    // serde_yaml reads `null` into a string as the text "null", so read the value as optional
    // and refuse the missing one.
    match Option::<T>::deserialize(deserializer)? {
        Some(value) => Ok(Some(value)),
        None => Err(serde::de::Error::custom(
            "needs a value: leave the key out for the default",
        )),
    }
}

impl Default for RunnerLabels {
    fn default() -> Self {
        Self(vec![DEFAULT_PLANNER_RUNNER.to_string()])
    }
}

/// How the planner checks the repository out.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PlannerCheckout {
    /// Every file, as the jobs check out
    #[default]
    Full,
    /// Only the config and cigen's scripts, as a blobless partial clone; every other file is read
    /// from git
    Sparse,
}

/// One runner label or a list of them, as written.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(try_from = "Value", into = "Value")]
#[schemars(with = "RunnerLabelsDocument")]
pub struct RunnerLabels(pub Vec<String>);

impl RunnerLabels {
    /// As GitHub's `runs-on` takes it: a string for one label, a list for several.
    pub fn to_yaml(&self) -> Value {
        Value::from(self.clone())
    }
}

impl From<RunnerLabels> for Value {
    fn from(labels: RunnerLabels) -> Self {
        match labels.0.as_slice() {
            [one] => Value::String(one.clone()),
            many => Value::Sequence(many.iter().cloned().map(Value::String).collect()),
        }
    }
}

impl TryFrom<Value> for RunnerLabels {
    type Error = String;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        let labels = match &value {
            Value::String(label) => vec![label.clone()],
            Value::Sequence(items) => items
                .iter()
                .map(|item| item.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if labels.is_empty() || labels.iter().any(|label| label.trim().is_empty()) {
            let written = serde_yaml::to_string(&value).unwrap_or_default();
            return Err(format!(
                "`runs_on` must be a runner label or a list of labels, not `{}`",
                written.trim()
            ));
        }
        Ok(Self(labels))
    }
}

/// The shapes `runs_on` takes, for the JSON schema.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum RunnerLabelsDocument {
    /// One runner label
    One(String),
    /// Labels a self-hosted runner must all have
    Many(Vec<String>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_label_or_a_list() {
        let parse = |yaml: &str| serde_yaml::from_str::<PlannerConfig>(yaml);
        let one = parse("runs_on: ubuntu-24.04-arm").unwrap().runs_on.unwrap();
        assert_eq!(one.0, ["ubuntu-24.04-arm"]);
        assert_eq!(one.to_yaml(), Value::from("ubuntu-24.04-arm"));
        let many = parse("runs_on: [self-hosted, linux]")
            .unwrap()
            .runs_on
            .unwrap();
        assert_eq!(many.0, ["self-hosted", "linux"]);
        assert!(many.to_yaml().is_sequence());
        for bad in [
            "runs_on: []",
            "runs_on: ''",
            "runs_on: [a, 1]",
            "runs_on: { group: g }",
        ] {
            let error = parse(bad).unwrap_err().to_string();
            assert!(
                error.contains("must be a runner label or a list"),
                "{bad}: {error}"
            );
        }
        assert!(parse("runs-on: x").is_err());
    }

    #[test]
    fn each_key_is_unset_unless_it_says() {
        let parse = |yaml: &str| serde_yaml::from_str::<PlannerConfig>(yaml);
        let plain = parse("runs_on: ubuntu-24.04-arm").unwrap();
        assert_eq!(plain.checkout, None);
        assert_eq!(plain.gate_name, None);
        let sparse = parse("checkout: sparse").unwrap();
        assert_eq!(sparse.checkout, Some(PlannerCheckout::Sparse));
        assert_eq!(sparse.runs_on, None);
        assert!(parse("checkout: shallow").is_err());
        for null in [
            "runs_on: null",
            "runs_on:",
            "checkout: ~",
            "gate_name: null",
        ] {
            assert!(parse(null).is_err(), "{null}");
        }
        assert_eq!(
            parse("gate_name: ci-required")
                .unwrap()
                .gate_name
                .as_deref(),
            Some("ci-required")
        );
    }
}
