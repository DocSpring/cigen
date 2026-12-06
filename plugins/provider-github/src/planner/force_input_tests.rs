use super::*;

fn declared(on: &str) -> String {
    let mut on: Value = serde_yaml::from_str(on).unwrap();
    declare_force_input(&mut on);
    serde_yaml::to_string(&on).unwrap()
}

const FORCE: &str = "    cigen_force:\n      description: Run every job, even one that passed before with \
                     the same inputs\n      type: boolean\n      default: false\n";

#[test]
fn every_form_of_a_dispatch_trigger_gets_the_input() {
    let expected = format!("workflow_dispatch:\n  inputs:\n{FORCE}");
    for on in [
        "workflow_dispatch",
        "[workflow_dispatch]",
        "workflow_dispatch:",
        "workflow_dispatch: {}",
        "workflow_dispatch: { inputs: }",
        "workflow_dispatch: { inputs: {} }",
    ] {
        assert_eq!(declared(on), expected, "{on}");
    }
}

#[test]
fn a_list_of_events_keeps_its_other_events() {
    assert_eq!(
        declared("[push, workflow_dispatch]"),
        format!("push: null\nworkflow_dispatch:\n  inputs:\n{FORCE}")
    );
}

#[test]
fn the_workflows_own_inputs_stay_beside_it() {
    assert_eq!(
        declared("workflow_dispatch: { inputs: { target: { type: string } } }"),
        format!("workflow_dispatch:\n  inputs:\n    target:\n      type: string\n{FORCE}")
    );
}

#[test]
fn a_cigen_force_the_workflow_declares_is_kept() {
    let on = "workflow_dispatch:\n  inputs:\n    cigen_force:\n      type: string\n";
    assert_eq!(declared(on), on);
}

#[test]
fn a_workflow_without_a_dispatch_trigger_is_left_alone() {
    for on in [
        "push",
        "[push, pull_request]",
        "push:\n  branches:\n  - main\n",
        "[push, { workflow_dispatch: null }]",
    ] {
        let unchanged = serde_yaml::to_string(&serde_yaml::from_str::<Value>(on).unwrap()).unwrap();
        assert_eq!(declared(on), unchanged, "{on}");
    }
}
