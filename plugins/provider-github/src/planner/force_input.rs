//! The `cigen_force` input the planner reads on a manual run.
//!
//! `cigen_plan` reads `github.event.inputs.cigen_force`, and `true` runs every job. GitHub (and
//! actionlint) know only the inputs a `workflow_dispatch` trigger declares, so cigen declares it on
//! every planned workflow that has the trigger. A workflow without `workflow_dispatch` gets none:
//! cigen never adds a trigger. An input the workflow already declares under that name is kept.

use serde_yaml::{Mapping, Value};

pub(crate) const FORCE_INPUT: &str = "cigen_force";
const DISPATCH: &str = "workflow_dispatch";

fn force_input() -> Value {
    let mut input = Mapping::new();
    input.insert(
        "description".into(),
        "Run every job, even one that passed before with the same inputs".into(),
    );
    input.insert("type".into(), "boolean".into());
    input.insert("default".into(), false.into());
    Value::Mapping(input)
}

/// Declares `cigen_force` on `on`'s `workflow_dispatch` trigger, in any of the forms `on` takes:
/// one event, a list of events, or a mapping. A form GitHub would reject is left for it to report.
pub(crate) fn declare_force_input(on: &mut Value) {
    match on {
        Value::String(event) if event == DISPATCH => {
            *on = Value::Mapping(Mapping::from_iter([(event.as_str().into(), Value::Null)]));
        }
        Value::Sequence(events)
            if events.iter().any(|event| event.as_str() == Some(DISPATCH))
                && events.iter().all(Value::is_string) =>
        {
            *on = Value::Mapping(
                events
                    .iter()
                    .map(|event| (event.clone(), Value::Null))
                    .collect(),
            );
        }
        _ => {}
    }
    let Some(trigger) = on.as_mapping_mut().and_then(|on| on.get_mut(DISPATCH)) else {
        return;
    };
    if trigger.is_null() {
        *trigger = Value::Mapping(Mapping::new());
    }
    let Some(trigger) = trigger.as_mapping_mut() else {
        return;
    };
    let inputs = trigger
        .entry("inputs".into())
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    if inputs.is_null() {
        *inputs = Value::Mapping(Mapping::new());
    }
    if let Some(inputs) = inputs.as_mapping_mut()
        && !inputs.contains_key(FORCE_INPUT)
    {
        inputs.insert(FORCE_INPUT.into(), force_input());
    }
}

#[cfg(test)]
#[path = "force_input_tests.rs"]
mod tests;
