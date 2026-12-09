//! "main after the queue" end to end in mockci: under a merge queue, the push of a commit to
//! `main` skips each job the merge group that tested that commit passed with the same hash, so
//! a job the pull request changed runs on the pull request and in the queue, not a third time.
//! The fail-open cases are in `main_after_queue_fails_open.rs`.

mod support;

use cigen_mockci::Outcome;
use support::planner::{
    break_planner, change, fixture, fixture_with_jobs, fixture_with_settings, green, ran, run,
};
use support::queue::{changed, group, main_push, merge_group, plan_log, queue_reason};

#[test]
fn main_skips_the_jobs_its_merge_group_passed_and_records_them() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let (mut sim, sha) = changed(&repo, |_| {});
    let group = group(&mut sim, 1, &sha);

    let main = main_push(&mut sim, &sha);
    assert!(ran(&main).is_empty(), "{main}");
    let log = plan_log(&main);
    assert_eq!(log.matches(&queue_reason(&group)).count(), 2, "{log}");
    // `docs` wasn't in the merge group's file (it skipped there on main's pass), and skips on
    // main's own lookup, as before.
    let gate = main.job("cigen_gate");
    assert!(
        gate.ran("Record build") && gate.ran("Record test"),
        "{main}"
    );
    assert!(!gate.ran("Record docs"), "{main}");
    assert!(!gate.ran("Hand the passes to the default branch"), "{main}");

    // main recorded them: the next merge group of that tree skips on main's pass.
    let next = run(&mut sim, &merge_group(2, &sha));
    green(&next);
    assert!(ran(&next).is_empty(), "{next}");
}

/// Only the commit the merge group tested, and only a line with exactly the planned hash.
#[test]
fn another_commit_or_another_hash_runs() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let (mut sim, sha) = changed(&repo, |_| {});
    group(&mut sim, 1, &sha);
    let later = change(&repo, "tests/test.sh", "echo testing, changed\n");
    let main = main_push(&mut sim, &later);
    assert_eq!(ran(&main), ["build", "test"], "{main}");

    // The merge group's line for `build` holds another hash: `build` runs, `test` still skips.
    let repo = fixture();
    let (mut sim, _) = changed(&repo, |_| {});
    // The record script writes every job's line; `${1#test}` is empty for `test` alone.
    let sha = break_planner(
        &repo,
        "printf '%s %s\\n' \"$1\" \"$JOB_HASH\"",
        "printf '%s %s\\n' \"$1\" \"$JOB_HASH${1#test}\"",
    );
    group(&mut sim, 1, &sha);
    let main = main_push(&mut sim, &sha);
    assert_eq!(ran(&main), ["build"], "{main}");
}

/// "Re-run failed jobs": the second attempt's file holds the job it kept from the first, with
/// its hash, so `main` skips both.
#[test]
fn a_rerun_merge_group_hands_on_the_jobs_it_kept() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let state = tempfile::tempdir().unwrap();
    let flaky = state.path().join("failed-once");
    let (mut sim, sha) = changed(&repo, |repo| {
        repo.write(
            "tests/test.sh",
            "if [ ! -e \"$FLAKY_STATE\" ]; then touch \"$FLAKY_STATE\"; exit 1; fi\necho testing\n",
        );
    });
    sim.runner_env("FLAKY_STATE", flaky.to_str().unwrap());

    let failed = run(&mut sim, &merge_group(1, &sha));
    assert_eq!(failed.job("test").result, Outcome::Failure, "{failed}");
    let rerun = sim.rerun_failed(&failed).unwrap();
    assert_eq!(rerun.attempt, 2);
    green(&rerun);
    assert!(rerun.job("test").ran("Run tests"), "{rerun}");

    let main = main_push(&mut sim, &sha);
    assert!(ran(&main).is_empty(), "{main}");
    let log = plan_log(&main);
    assert!(log.contains("cigen-passes-2"), "{log}");
    assert_eq!(log.matches(&queue_reason(&rerun)).count(), 2, "{log}");
}

/// A workflow `permissions` block keeps every key it sets; the plan job adds `actions: read`.
#[test]
fn the_plan_job_reads_runs_under_the_workflows_permissions() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with_settings("    github:\n      permissions:\n        contents: read\n");
    let (mut sim, sha) = changed(&repo, |_| {});
    group(&mut sim, 1, &sha);
    let main = main_push(&mut sim, &sha);
    assert!(ran(&main).is_empty(), "{main}");
}

/// A job's own upload under the name the gate uses (an expression `cigen validate` can't read)
/// fails the merge group's gate: it never records less than it passed in silence.
#[test]
fn an_upload_that_takes_the_gates_name_fails_the_merge_group() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let publish = "      publish:\n        image: rust:latest\n        steps:\n          \
                   - run: { name: Report, command: mkdir -p out && echo report > out/report }\n          \
                   - uses: actions/upload-artifact@v4\n            with:\n              \
                   name: \"${{ format('cigen-{0}-{1}', 'passes', github.run_attempt) }}\"\n              \
                   path: out\n";
    let repo = fixture_with_jobs("", "", publish);
    let (mut sim, sha) = changed(&repo, |_| {});
    let group = run(&mut sim, &merge_group(1, &sha));
    let gate = group.job("cigen_gate");
    assert_eq!(gate.result, Outcome::Failure, "{group}");
    let upload = gate.step("Hand the passes to the default branch");
    assert_eq!(upload.outcome, Outcome::Failure, "{group}");
    assert!(upload.log.contains("already exists"), "{}", upload.log);
}

/// Only a push to the default branch looks for a merge group: a pull request of the same commit
/// never does, and runs what changed.
#[test]
fn only_the_default_branch_looks() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let (mut sim, sha) = changed(&repo, |_| {});
    group(&mut sim, 1, &sha);
    let pull = run(
        &mut sim,
        &cigen_mockci::Event::PullRequest {
            number: 1,
            head: "feature".into(),
            base: "main".into(),
            sha: sha.clone(),
        },
    );
    green(&pull);
    let plan = pull.job("cigen_plan");
    assert!(
        !plan.ran("Find the merge group that tested this commit"),
        "{pull}"
    );
    assert_eq!(ran(&pull), ["build", "test"], "{pull}");
    // And `main` still finds it.
    assert!(ran(&main_push(&mut sim, &sha)).is_empty());
}
