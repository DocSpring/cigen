use super::files;
use serde_yaml::Value;

fn steps() -> Vec<Value> {
    let action: Value = serde_yaml::from_str(&files().1).unwrap();
    action["runs"]["steps"].as_sequence().unwrap().clone()
}

/// Inputs are strings, and `'false'` is truthy: a condition that read one bare would run its step
/// for a producer that never ran.
#[test]
fn every_condition_compares_its_inputs_with_true() {
    for step in steps() {
        let Some(condition) = step["if"].as_str() else {
            continue;
        };
        for (at, _) in condition.match_indices("inputs.") {
            let rest = &condition[at + "inputs.".len()..];
            let name_end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(rest.len());
            assert!(
                rest[name_end..].starts_with(" == 'true'"),
                "{condition}: `inputs.{}` isn't compared with 'true'",
                &rest[..name_end]
            );
        }
    }
}

#[test]
fn every_run_step_names_bash() {
    for step in steps() {
        if step.get("run").is_some() {
            assert_eq!(step["shell"].as_str(), Some("bash"), "{step:?}");
        }
    }
}

/// The steps the inline form runs, under the same conditions.
#[test]
fn it_runs_the_inline_steps_under_their_conditions() {
    let steps = steps();
    let conditions: Vec<Option<&str>> = steps.iter().map(|step| step["if"].as_str()).collect();
    let restores = "inputs.restores == 'true' && inputs.skipped == 'true'";
    assert_eq!(
        conditions,
        [
            None,
            Some("inputs.ran == 'true'"),
            Some(restores),
            Some(format!("inputs.ran == 'true' || ({restores})").as_str()),
        ]
    );
    assert_eq!(steps[1]["continue-on-error"], Value::Bool(true));
    assert_eq!(
        steps[3]["run"].as_str(),
        Some("bash \"$GITHUB_WORKSPACE/.github/cigen/outputs-unpack.bash\"")
    );
}
