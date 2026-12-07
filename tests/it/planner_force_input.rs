//! A planned workflow with a `workflow_dispatch` trigger declares the `cigen_force` input its
//! planner reads, so a manual run can ask for every job and actionlint knows the input. A
//! workflow without the planner reads no such input and gets none, and no workflow gains a
//! trigger it didn't have.

use crate::support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

fn generated(on: &str, skip: &str) -> Value {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: {skip}\n    github:\n      on: {on}\n    \
             jobs:\n      test:\n        inputs: ['src/**']\n        steps:\n          \
             - run: echo test\n"
        ),
    )
    .write("src/lib.txt", "x\n")
    .generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    serde_yaml::from_str(&workflow).unwrap()
}

#[test]
fn a_planned_workflow_run_by_hand_declares_cigen_force() {
    let workflow = generated("[push, workflow_dispatch]", "planner");
    let force = &workflow["on"]["workflow_dispatch"]["inputs"]["cigen_force"];
    assert_eq!(force["type"], Value::from("boolean"), "{workflow:?}");
    assert_eq!(force["default"], Value::from(false), "{workflow:?}");
    assert!(
        workflow["on"]["push"].is_null(),
        "push stays a trigger: {workflow:?}"
    );
    let plan = serde_yaml::to_string(&workflow["jobs"]["cigen_plan"]).unwrap();
    assert!(
        plan.contains("${{ github.event.inputs.cigen_force }}"),
        "{plan}"
    );
}

#[test]
fn a_workflow_without_the_planner_or_a_dispatch_trigger_gets_no_input() {
    let workflow = generated("[push, workflow_dispatch]", "in_job");
    assert!(workflow["jobs"].get("cigen_plan").is_none(), "{workflow:?}");
    assert_eq!(
        workflow["on"],
        serde_yaml::from_str::<Value>("[push, workflow_dispatch]").unwrap()
    );

    let workflow = generated("[push]", "planner");
    assert_eq!(
        workflow["on"],
        serde_yaml::from_str::<Value>("[push]").unwrap()
    );
}
