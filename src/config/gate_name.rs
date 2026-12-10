//! `planner: { gate_name }` (#577): the name a workflow's gate reports its check under, so a
//! project that already requires a check by name keeps it. Branch protection and rulesets match
//! a required check by name only, so the name must be a fixed text, no other gate's, and no other
//! job's in the workflow: either would let a check that isn't the gate satisfy the rule.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;
use std::collections::BTreeMap;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let mut taken: BTreeMap<&str, &str> = BTreeMap::new();
    for (name, workflow) in &config.workflows {
        let Some(gate_name) = workflow
            .planner
            .as_ref()
            .and_then(|planner| planner.gate_name.as_deref())
        else {
            continue;
        };
        let at = ["workflows", name.as_str(), "planner", "gate_name"];
        let error = |message: String, fix: &str| {
            ConfigError::new(ErrorCode::InvalidGateName, message)
                .at(&at)
                .suggest(fix.to_string())
        };
        if gate_name.trim().is_empty() {
            errors.push(error(
                format!("workflow `{name}`'s `gate_name` is empty"),
                "Name the check the gate reports under, such as the required check it replaces, or remove `gate_name`.",
            ));
            continue;
        }
        if gate_name.contains("${{") {
            errors.push(error(
                format!("workflow `{name}`'s `gate_name` `{gate_name}` is an expression, but a required check is matched by a fixed name"),
                "Write the check's name as plain text.",
            ));
            continue;
        }
        if let Some(other) = taken.insert(gate_name, name) {
            errors.push(error(
                format!("workflows `{other}` and `{name}` both name their gate `{gate_name}`: a required check of that name would pass when either gate did"),
                "Give each workflow's gate a name of its own.",
            ));
        }
        let clash = config.jobs.iter().find(|(id, job)| {
            job.workflow.as_deref() == Some(name.as_str())
                && (id.as_str() == gate_name
                    || job
                        .github
                        .as_ref()
                        .and_then(|github| github.get("name"))
                        .and_then(|value| value.as_str())
                        == Some(gate_name))
        });
        if let Some((id, _)) = clash {
            errors.push(error(
                format!("workflow `{name}`'s gate is named `{gate_name}`, which job `{id}` reports its check under too, so that job's check could pass the required check in the gate's place"),
                &format!("Remove job `{id}` (the gate checks every job, as a job that checked the others' results did), or give the gate another name."),
            ));
        }
    }
    errors
}
