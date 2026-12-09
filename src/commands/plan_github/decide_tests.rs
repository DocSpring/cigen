//! The planner's decision over plain edges, with no `after` or restored edge.
use super::*;

fn lookups(planned: &[(&str, &str)], needs: &[(&str, &str)]) -> Lookups {
    let mut lookups = Lookups {
        planned: planned
            .iter()
            .map(|(job, hit)| (job.to_string(), hit.to_string()))
            .collect(),
        run_attempt: 1,
        ..Lookups::default()
    };
    for (job, need) in needs {
        lookups
            .needs
            .entry(job.to_string())
            .or_default()
            .insert(need.to_string());
    }
    lookups
}

fn skipped(plan: &BTreeMap<String, Decision>) -> Vec<&str> {
    plan.iter()
        .filter(|(_, decision)| decision.skip)
        .map(|(job, _)| job.as_str())
        .collect()
}

#[test]
fn only_an_exact_hit_skips() {
    let plan = decide(&lookups(
        &[
            ("hit", "true"),
            ("miss", "false"),
            ("failed", ""),
            ("odd", "TRUE"),
        ],
        &[],
    ));
    assert_eq!(skipped(&plan), ["hit"]);
    assert_eq!(
        plan["failed"].reason,
        "no pass for this hash, or the lookup failed"
    );
}

#[test]
fn a_job_that_a_running_job_needs_runs_too() {
    // test needs build, deploy needs test: deploy runs, so test and build run.
    let plan = decide(&lookups(
        &[("build", "true"), ("test", "true"), ("deploy", "false")],
        &[("test", "build"), ("deploy", "test")],
    ));
    assert!(skipped(&plan).is_empty(), "{plan:?}");
    assert_eq!(
        plan["build"].reason,
        "passed before, but `test` needs it and runs"
    );

    // Everything passed: everything skips.
    let plan = decide(&lookups(
        &[("build", "true"), ("test", "true")],
        &[("test", "build")],
    ));
    assert_eq!(skipped(&plan), ["build", "test"]);
}

/// `report` needs `mid`, left out because its own `if` decides (`always()`), which needs
/// `low`: when `report` runs, `low` runs too, so what `mid` passes on from it is there.
/// Nothing running needs `mid` when `report` skips, so then `low` may skip.
#[test]
fn a_running_job_runs_the_needs_of_a_job_that_decides_itself() {
    let needs = [("mid", "low"), ("report", "mid")];
    let plan = decide(&lookups(&[("low", "true"), ("report", "false")], &needs));
    assert!(skipped(&plan).is_empty(), "{plan:?}");
    assert_eq!(
        plan["low"].reason,
        "passed before, but `mid` needs it and runs"
    );
    let plan = decide(&lookups(&[("low", "true"), ("report", "true")], &needs));
    assert_eq!(skipped(&plan), ["low", "report"]);
}

#[test]
fn a_job_the_planner_doesnt_plan_always_runs_and_keeps_its_needs() {
    let mut input = lookups(&[("build", "true")], &[("matrix_test", "build")]);
    input
        .always
        .insert("matrix_test".into(), "runs GitHub's own matrix".into());
    let plan = decide(&input);
    assert!(skipped(&plan).is_empty(), "{plan:?}");
}

#[test]
fn rerun_all_force_and_schedule_run_everything() {
    let mut input = lookups(&[("build", "true")], &[]);
    input.run_attempt = 2;
    assert!(skipped(&decide(&input)).is_empty());
    input.run_attempt = 1;
    input.force = true;
    assert!(skipped(&decide(&input)).is_empty());
    input.force = false;
    input.scheduled = true;
    assert!(skipped(&decide(&input)).is_empty());
}

/// A job the merge group recorded with this hash skips on `main` like a hit, and stays under
/// every rule a hit is: a running dependent runs it, and a forced, scheduled or re-run run runs
/// everything.
#[test]
fn a_merge_group_pass_skips_like_a_hit() {
    let queued = |lookups: &mut Lookups| {
        lookups.queued = [("build", "77"), ("lint", "77")]
            .into_iter()
            .map(|(job, run)| (job.to_string(), run.to_string()))
            .collect();
    };
    let mut both = lookups(
        &[("build", ""), ("test", ""), ("lint", "false")],
        &[("test", "build")],
    );
    queued(&mut both);
    let plan = decide(&both);
    assert_eq!(skipped(&plan), ["lint"]);
    assert_eq!(
        plan["build"].reason,
        "passed before, but `test` needs it and runs"
    );
    assert_eq!(
        plan["lint"].reason,
        "passed with this hash in the merge group that tested this commit (run 77)"
    );

    for (force, scheduled, run_attempt) in [(true, false, 1), (false, true, 1), (false, false, 2)] {
        let mut all = lookups(&[("lint", "")], &[]);
        queued(&mut all);
        all.force = force;
        all.scheduled = scheduled;
        all.run_attempt = run_attempt;
        assert!(skipped(&decide(&all)).is_empty());
    }
}
