//! `main` after the queue leaves out a job that reads the event or the ref it runs under: it may
//! have skipped work in the merge group (a step only on `push`, a deploy on `main`) that it does
//! on `main`, so `main` runs it. A job that reads neither still skips on the merge group's pass.

mod support;

use cigen_mockci::Outcome;

use support::planner::{fixture_with_jobs, green, ran, run};
use support::queue::{changed, merge_group, plan_log};

/// A job named `publish` built from `src/` whose second step is `step`.
fn publish(step: &str) -> String {
    format!(
        "      publish:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: {{ name: Build it, command: sh src/build.sh }}\n          - {step}\n"
    )
}

#[test]
fn a_job_that_reads_the_event_or_ref_runs_on_main_after_its_merge_group() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for step in [
        "run: { name: Push only, command: 'echo PUSHED', if: \"github.event_name == 'push'\" }",
        "run: { name: Push only, command: 'echo PUSHED', if: \"GitHub.Ref == 'refs/heads/main'\" }",
        "run: { name: Push only, command: '[ \"$GITHUB_EVENT_NAME\" != push ] || echo PUSHED' }",
    ] {
        let repo = fixture_with_jobs("", "", &publish(step));
        let (mut sim, sha) = changed(&repo, |_| {});
        let group = run(&mut sim, &merge_group(1, &sha));
        green(&group);
        assert_eq!(group.job("publish").result, Outcome::Success, "{group}");

        let main = run(&mut sim, &support::skip::push(&sha));
        green(&main);
        // The control: `build` and `test` read neither, and skip on the merge group's pass.
        assert!(ran(&main).is_empty(), "{step}\n{main}\n{}", plan_log(&main));
        let publish = main.job("publish");
        assert_eq!(publish.result, Outcome::Success, "{step}\n{main}");
        assert!(publish.ran("Push only"), "{step}\n{main}");
    }
}
