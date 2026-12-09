//! "main after the queue" fails open: whenever `main` can't be sure which merge group run tested
//! its commit, or what that run passed, every job runs as it would without a merge queue.

mod support;

use serde_json::{Value, json};
use support::planner::{break_planner, fixture, ran};
use support::queue::{changed, group, main_push, plan_log};

/// A run the Actions API lists for the commit: the merge group's, with `change` applied.
fn listed(group_run: i64, sha: &str, change: impl FnOnce(&mut Value)) -> Value {
    let mut run = json!({
        "id": group_run + 100,
        "path": ".github/workflows/ci.yml",
        "event": "merge_group",
        "head_sha": sha,
        "status": "completed",
        "conclusion": "success",
        "run_attempt": 1,
        "repository": { "id": 1001, "full_name": "mockci/repo" },
        "head_repository": { "id": 1001, "full_name": "mockci/repo" },
    });
    change(&mut run);
    run
}

/// Runs the merge group, applies `fault` to the simulator, pushes to `main`, and asserts both
/// changed jobs ran there and the plan says `why`.
fn runs_on_main(
    why: &str,
    fault: impl FnOnce(&mut cigen_mockci::Simulator, i64, &str),
) -> cigen_mockci::RunReport {
    let repo = fixture();
    let (mut sim, sha) = changed(&repo, |_| {});
    let group = group(&mut sim, 1, &sha);
    fault(&mut sim, group.run_id, &sha);
    let main = main_push(&mut sim, &sha);
    assert_eq!(ran(&main), ["build", "test"], "{why}\n{main}");
    let log = plan_log(&main);
    assert!(log.contains(why), "{why}\n{log}");
    main
}

#[test]
fn an_api_error_or_refusal_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    runs_on_main("the Actions API answered 502", |sim, _, _| {
        sim.api_status(Some(502));
    });
    runs_on_main("the Actions API answered 403", |sim, _, _| {
        sim.api_status(Some(403));
    });
}

/// An answer that isn't JSON, or isn't a list of runs, counts nothing.
#[test]
fn a_malformed_api_answer_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    runs_on_main("the Actions API's answer isn't JSON", |sim, _, _| {
        sim.api_body(Some("<html>Service Unavailable</html>"));
    });
    runs_on_main(
        "the Actions API's answer has no `workflow_runs`",
        |sim, _, _| {
            sim.api_body(Some(r#"{"total_count": 1, "workflow_runs": "soon"}"#));
        },
    );
}

/// An API that doesn't answer within the plan's deadline (20 seconds) counts nothing, and the
/// plan goes on.
#[test]
fn a_stalled_api_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    runs_on_main("the request failed", |sim, _, _| {
        sim.api_stall(Some(std::time::Duration::from_secs(25)));
    });
}

#[test]
fn more_than_one_page_of_runs_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    runs_on_main("more than 100 merge group runs", |sim, run, sha| {
        sim.api_page_size(1)
            .api_extra_run(listed(run, sha, |run| run["conclusion"] = json!("failure")));
    });
}

#[test]
fn a_run_still_in_progress_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    runs_on_main(
        "no merge group run that concluded success",
        |sim, run, _| {
            sim.api_in_progress(run);
        },
    );
}

/// The newest successful run counts: when its artifact can't be downloaded (expired, never
/// uploaded), nothing counts, even though an older run's file is there.
#[test]
fn a_missing_artifact_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let main = runs_on_main("its passes are in cigen-passes-1", |sim, run, sha| {
        sim.api_extra_run(listed(run, sha, |_| {}));
    });
    let download = main
        .job("cigen_plan")
        .step("Download the merge group's passes");
    assert_eq!(download.outcome, cigen_mockci::Outcome::Failure, "{main}");
}

/// The merge group's artifact expired (kept a day): the download fails, so every job runs.
#[test]
fn an_expired_artifact_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let main = runs_on_main("its passes are in cigen-passes-1", |sim, run, _| {
        sim.expire_artifacts(run).unwrap();
    });
    let download = main
        .job("cigen_plan")
        .step("Download the merge group's passes");
    assert_eq!(download.outcome, cigen_mockci::Outcome::Failure, "{main}");
    assert!(
        download.log.contains("Artifact not found"),
        "{}",
        download.log
    );
}

/// A passes file that isn't `<job> <hash>` lines counts nothing.
#[test]
fn an_unreadable_passes_file_runs_every_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let (mut sim, _) = changed(&repo, |_| {});
    let sha = break_planner(
        &repo,
        "printf '%s %s\\n' build \"$CIGEN_PASS_0\"",
        "printf '%s %s extra\\n' build \"$CIGEN_PASS_0\"",
    );
    group(&mut sim, 1, &sha);
    let main = main_push(&mut sim, &sha);
    assert_eq!(ran(&main), ["build", "test"], "{main}");
    let log = plan_log(&main);
    assert!(log.contains("passes file isn't one"), "{log}");
}

/// Another repository's queue (a fork's) for the same commit and workflow file, newer and
/// successful, never counts, nor a run whose head came from one: `main` still uses its own.
#[test]
fn a_run_from_another_repository_never_counts() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for (field, why) in [
        ("repository", "another repository's queue"),
        ("head_repository", "a fork's head"),
    ] {
        let repo = fixture();
        let (mut sim, sha) = changed(&repo, |_| {});
        let group = group(&mut sim, 1, &sha);
        sim.api_extra_run(listed(group.run_id, &sha, |run| {
            run[field] = json!({ "id": 4242, "full_name": "someone/fork" });
        }));
        let main = main_push(&mut sim, &sha);
        assert!(ran(&main).is_empty(), "{why}\n{main}");
        let log = plan_log(&main);
        assert!(
            log.contains(&format!("merge group run {} tested", group.run_id)),
            "{why}\n{log}"
        );
    }
}
