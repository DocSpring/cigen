//! The scope and the `steps` context of a composite action's steps.

use super::Run;
use super::files::report;
use crate::expr::{Scope, Status, Value};
use crate::report::Outcome;
use serde_yaml::{Mapping, Value as Yaml};
use std::collections::BTreeMap;

impl Run<'_> {
    /// The scope of one of the action's steps: the caller's, with the action's `inputs`, its
    /// own `steps`, and what its steps wrote to `GITHUB_ENV` and the step's `env` in `env`.
    pub(super) fn scope(
        &self,
        inputs: &BTreeMap<String, String>,
        own_steps: &BTreeMap<String, Value>,
        failed: bool,
        step_env: &BTreeMap<String, String>,
    ) -> Scope {
        let mut scope = self.caller.scope.clone();
        if failed {
            scope.status = Status::Failure;
        }
        if let Value::Object(contexts) = &mut scope.contexts {
            let inputs = inputs
                .iter()
                .map(|(key, value)| (key.clone(), Value::string(value.clone())));
            contexts.insert("inputs".into(), Value::object(inputs));
            contexts.insert("steps".into(), Value::Object(own_steps.clone()));
            let mut env = match contexts.get("env") {
                Some(Value::Object(env)) => env.clone(),
                _ => BTreeMap::new(),
            };
            for (key, value) in self.env.iter().chain(step_env) {
                env.insert(key.clone(), Value::string(value.clone()));
            }
            contexts.insert("env".into(), Value::Object(env));
        }
        scope
    }

    pub(super) fn record(
        &mut self,
        step: &Mapping,
        name: &str,
        (outcome, conclusion): (Outcome, Outcome),
        log: String,
        own_steps: &mut BTreeMap<String, Value>,
        outputs: Option<BTreeMap<String, String>>,
    ) {
        if let Some(id) = step.get("id").and_then(Yaml::as_str) {
            let outputs = outputs
                .unwrap_or_default()
                .into_iter()
                .map(|(key, value)| (key, Value::string(value)));
            own_steps.insert(
                id.to_string(),
                Value::object([
                    ("outputs", Value::object(outputs)),
                    ("outcome", Value::string(outcome.as_str())),
                    ("conclusion", Value::string(conclusion.as_str())),
                ]),
            );
        }
        self.reports.push(report(
            &Yaml::Mapping(step.clone()),
            name.to_string(),
            outcome,
            conclusion,
            log,
            self.caller.name,
        ));
    }
}
