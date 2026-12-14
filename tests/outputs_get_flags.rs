//! The `outputs-get` action (`outputs_action.rs`) runs a step only when its flag is `'true'`: a
//! composite action's inputs are strings, and `'false'` is a non-empty string, so a condition that
//! read a flag bare would download, restore or unpack for a producer that never ran.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::artifacts::{BUILD, fixture};
use support::skip::{push, simulator};

const FLAGS: &str = ".github/workflows/flags.yml";

/// A workflow whose one job checks out and calls the generated action once a producer, each with
/// `with` (its flags, as a mapping's lines).
fn workflow(checkout: &str, calls: &[(&str, &str)]) -> String {
    let mut text = format!(
        "name: flags\non: push\njobs:\n  flags:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: {checkout}\n"
    );
    for (producer, flags) in calls {
        text.push_str(&format!(
            "      - name: Get {producer}'s outputs\n        uses: ./.github/cigen/outputs-get\n        with:\n          job: flags\n          producer: {producer}\n          outputs: dist\n{flags}"
        ));
    }
    text
}

/// The outcome of the action's step `name` in the call for `producer`.
fn step(run: &RunReport, producer: &str, name: &str) -> Outcome {
    let call = format!("Get {producer}'s outputs");
    run.job("flags")
        .steps
        .iter()
        .find(|step| step.action.as_deref() == Some(call.as_str()) && step.name == name)
        .unwrap_or_else(|| panic!("no `{name}` under `{call}`\n{run}"))
        .outcome
}

#[test]
fn a_flag_passed_as_false_runs_nothing_it_guards() {
    let repo = fixture(BUILD);
    let generated = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let checkout = generated
        .lines()
        .find_map(|line| line.trim().strip_prefix("uses: actions/checkout@"))
        .map(|pin| format!("actions/checkout@{pin}"))
        .expect("the generated workflow checks out");
    let flags = |ran: &str, skipped: &str, restores: &str| {
        format!(
            "          ran: '{ran}'\n          skipped: '{skipped}'\n          restores: '{restores}'\n"
        )
    };
    repo.write(
        FLAGS,
        &workflow(
            &checkout,
            &[
                // Neither ran nor skipped.
                ("none", &flags("false", "false", "false")),
                // Skipped, but this job doesn't restore it.
                ("unrestored", &flags("false", "true", "false")),
                // Restored only where skipped.
                ("ranout", &flags("false", "false", "true")),
            ],
        ),
    );
    let sha = repo.commit("call the action with false flags");
    let mut sim = simulator(&repo);
    let run = sim.run(FLAGS, &push(&sha)).unwrap();
    assert_eq!(run.job("flags").result, Outcome::Success, "{run}");
    for producer in ["none", "unrestored", "ranout"] {
        assert_eq!(
            step(&run, producer, "Clear the producer's outputs"),
            Outcome::Success,
            "{producer}\n{run}"
        );
        for name in [
            "Download the producer's outputs",
            "Restore the producer's outputs",
            "Unpack the producer's outputs",
        ] {
            assert_eq!(
                step(&run, producer, name),
                Outcome::Skipped,
                "{producer}: {name}\n{run}"
            );
        }
    }
}

/// A download that fails (no artifact) goes on to the unpack, which says why: the download's
/// `continue-on-error`, inside the action as in the inline steps.
#[test]
fn a_missing_artifact_fails_at_the_unpack() {
    let repo = fixture(BUILD);
    let generated = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let checkout = generated
        .lines()
        .find_map(|line| line.trim().strip_prefix("uses: actions/checkout@"))
        .map(|pin| format!("actions/checkout@{pin}"))
        .unwrap();
    repo.write(
        FLAGS,
        &workflow(
            &checkout,
            &[(
                "gone",
                "          ran: 'true'\n          skipped: 'false'\n          restores: 'false'\n",
            )],
        ),
    );
    let sha = repo.commit("call the action for a producer with no artifact");
    let mut sim = simulator(&repo);
    let run = sim.run(FLAGS, &push(&sha)).unwrap();
    let download = run
        .job("flags")
        .steps
        .iter()
        .find(|step| step.name == "Download the producer's outputs")
        .unwrap();
    assert_eq!(download.outcome, Outcome::Failure, "{run}");
    assert_eq!(download.conclusion, Outcome::Success, "{run}");
    assert_eq!(
        step(&run, "gone", "Unpack the producer's outputs"),
        Outcome::Failure,
        "{run}"
    );
    assert_eq!(run.job("flags").result, Outcome::Failure, "{run}");
}
