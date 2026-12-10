//! `planner: { gate_name }` (#577): the gate reports its check under a name the workflow gives,
//! so a project that already requires a check by name can point that rule at the gate, and branch protection needs no
//! change. And `planner:` resolves key by key: a workflow's own block sets only the keys it
//! names, and the rest come from the top level.

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::validate::validate;

/// `ci` (and `extra_workflows`), a `skip: planner` workflow with `workflow` (its keys) and job
/// `test`, which has `test_extra`, under `top` (top-level keys).
fn config(top: &str, workflow: &str, test_extra: &str, extra_workflows: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n{workflow}    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n{test_extra}        steps:\n          - run: cargo test\n\
         {extra_workflows}"
    )
}

/// The generated `ci` workflow of `config`.
fn generated(config: &str) -> (Value, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn f() {}\n")
        .generate();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    (serde_yaml::from_str(&text).unwrap(), text)
}

/// The steps of `job` as text, to find the planner's checkout options in.
fn steps_text(workflow: &Value, job: &str) -> String {
    serde_yaml::to_string(&workflow["jobs"][job]["steps"]).unwrap()
}

#[test]
fn the_gate_reports_under_its_gate_name_and_its_id_stays() {
    let (workflow, text) = generated(&config(
        "",
        "    planner:\n      gate_name: ci-required\n",
        "",
        "",
    ));
    let gate = &workflow["jobs"]["cigen_gate"];
    assert_eq!(gate["name"], Value::from("ci-required"), "{text}");
    // Only the gate is named.
    assert!(
        workflow["jobs"]["cigen_plan"].get("name").is_none(),
        "{text}"
    );

    // With none, the gate has no `name:`, and reports under its id as before.
    let (workflow, text) = generated(&config("", "", "", ""));
    assert!(
        workflow["jobs"]["cigen_gate"].get("name").is_none(),
        "{text}"
    );
}

/// A workflow's `planner:` with only `gate_name` holds the top level's `runs_on` and `checkout`;
/// a key it sets still wins.
#[test]
fn a_workflows_planner_sets_only_the_keys_it_names() {
    let top = "planner:\n  runs_on: ubuntu-24.04-arm\n  checkout: sparse\n";
    let (workflow, text) = generated(&config(
        top,
        "    planner:\n      gate_name: ci-required\n",
        "",
        "",
    ));
    for job in ["cigen_plan", "cigen_gate"] {
        assert_eq!(
            workflow["jobs"][job]["runs-on"],
            Value::from("ubuntu-24.04-arm"),
            "{job}: {text}"
        );
    }
    assert!(
        steps_text(&workflow, "cigen_plan").contains("sparse-checkout"),
        "{text}"
    );
    assert_eq!(
        workflow["jobs"]["cigen_gate"]["name"],
        Value::from("ci-required")
    );

    let (workflow, text) = generated(&config(
        top,
        "    planner:\n      runs_on: ubuntu-24.04\n",
        "",
        "",
    ));
    assert_eq!(
        workflow["jobs"]["cigen_plan"]["runs-on"],
        Value::from("ubuntu-24.04"),
        "{text}"
    );
    assert!(
        steps_text(&workflow, "cigen_plan").contains("sparse-checkout"),
        "{text}"
    );
}

/// The top level's `planner:` counts as used while a planned workflow leaves out a key it sets.
#[test]
fn a_top_level_planner_a_workflow_falls_back_to_is_used() {
    let (ok, errors) = validate(&config(
        "planner:\n  runs_on: ubuntu-24.04-arm\n",
        "    planner:\n      gate_name: ci-required\n",
        "",
        "",
    ));
    assert!(ok, "{errors:?}");

    // Every key it sets is the workflow's own: nothing reads it.
    let (ok, errors) = validate(&config(
        "planner:\n  runs_on: ubuntu-24.04-arm\n",
        "    planner:\n      runs_on: ubuntu-24.04\n",
        "",
        "",
    ));
    assert!(!ok);
    assert_eq!(errors[0].0, "unused_planner", "{errors:?}");
}

/// Each refusal, at the key, with its fix.
fn refused(config: &str, path: &str, text: &str) {
    let (ok, errors) = validate(config);
    assert!(!ok, "{config}");
    let found = errors
        .iter()
        .find(|(code, _, _)| code == "invalid_gate_name")
        .unwrap_or_else(|| panic!("no invalid_gate_name: {errors:?}"));
    assert_eq!(found.1, path, "{errors:?}");
    assert!(found.2.contains(text), "{text}: {errors:?}");
}

#[test]
fn a_gate_name_that_cant_name_one_gates_check_is_refused() {
    let named = "    planner:\n      gate_name: ci-required\n";
    refused(
        &config("planner:\n  gate_name: ci-required\n", "", "", ""),
        "planner.gate_name",
        "goes in that workflow's `planner:`",
    );
    refused(
        &config(
            "",
            "    planner:\n      gate_name: '${{ github.workflow }}'\n",
            "",
            "",
        ),
        "workflows.ci.planner.gate_name",
        "is an expression",
    );
    refused(
        &config("", "    planner:\n      gate_name: ' '\n", "", ""),
        "workflows.ci.planner.gate_name",
        "is empty",
    );
    // Two gates under one name: either would pass the required check.
    let other = "  docs:\n    skip: planner\n    planner:\n      gate_name: ci-required\n    jobs:\n      \
                 build:\n        image: rust:latest\n        inputs: ['docs/**']\n        steps:\n          \
                 - run: cargo doc\n";
    refused(
        &config("", named, "", other),
        "workflows.docs.planner.gate_name",
        "both name their gate `ci-required`",
    );
    // A job of the workflow under the same name, by its id or its `name:`.
    let job = "      ci-required:\n        image: rust:latest\n        steps:\n          - run: echo checked\n";
    let with_job = config("", named, "", "").replace("    jobs:\n", &format!("    jobs:\n{job}"));
    refused(
        &with_job,
        "workflows.ci.planner.gate_name",
        "job `ci-required` can report a check under too",
    );
    refused(
        &config("", named, "        github: { name: ci-required }\n", ""),
        "workflows.ci.planner.gate_name",
        "job `test` can report a check under too",
    );
}
