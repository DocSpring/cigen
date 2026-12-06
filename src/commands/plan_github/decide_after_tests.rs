//! The closure over `after` edges: a job in a running job's `after` may still skip.
use super::*;

/// `build` and `shard` both passed, `e2e` didn't; `build` has `shard` in its `after` and needs
/// `e2e` (the trial's frontend build, its unit-test shards and e2e tests).
fn trial(after: &[(&str, &str)]) -> Lookups {
    let mut lookups = Lookups {
        planned: [("build", "true"), ("shard", "true"), ("e2e", "false")]
            .into_iter()
            .map(|(job, hit)| (job.to_string(), hit.to_string()))
            .collect(),
        run_attempt: 1,
        ..Lookups::default()
    };
    for (job, need) in [("build", "shard"), ("build", "e2e")] {
        lookups
            .needs
            .entry(job.into())
            .or_default()
            .insert(need.into());
    }
    lookups.after = after
        .iter()
        .map(|(job, need)| (job.to_string(), need.to_string()))
        .collect();
    lookups
}

fn skipped(plan: &BTreeMap<String, Decision>) -> Vec<&str> {
    plan.iter()
        .filter(|(_, decision)| decision.skip)
        .map(|(job, _)| job.as_str())
        .collect()
}

#[test]
fn a_job_in_a_running_jobs_after_still_skips() {
    // `build`'s hash covers `e2e`'s, so it runs; it consumes nothing from `shard`.
    let mut input = trial(&[("build", "shard")]);
    input.planned.insert("build".into(), "false".into());
    let plan = decide(&input);
    assert_eq!(skipped(&plan), ["shard"], "{plan:?}");
    assert_eq!(
        plan["shard"].reason,
        "passed before with this hash; `shard` is in `build`'s `after`: `build` consumes nothing from it"
    );
}

#[test]
fn without_after_the_same_job_runs() {
    let mut input = trial(&[]);
    input.planned.insert("build".into(), "false".into());
    let plan = decide(&input);
    assert!(skipped(&plan).is_empty(), "{plan:?}");
    assert_eq!(
        plan["shard"].reason,
        "passed before, but `build` needs it and runs"
    );
}

#[test]
fn a_need_beside_an_after_job_is_still_forced() {
    // `e2e` passed too, but `build` needs it, so it runs with `build`; `shard` doesn't.
    let mut input = trial(&[("build", "shard")]);
    input.planned.insert("build".into(), "false".into());
    input.planned.insert("e2e".into(), "true".into());
    let plan = decide(&input);
    assert_eq!(skipped(&plan), ["shard"], "{plan:?}");
    assert!(!plan["e2e"].skip);
}

#[test]
fn an_after_jobs_own_needs_skip_with_it() {
    // `shard` needs `install`: with `shard` skipped, nothing that runs needs `install`.
    let mut input = trial(&[("build", "shard")]);
    input.planned.insert("build".into(), "false".into());
    input.planned.insert("install".into(), "true".into());
    input
        .needs
        .entry("shard".into())
        .or_default()
        .insert("install".into());
    let plan = decide(&input);
    assert_eq!(skipped(&plan), ["install", "shard"], "{plan:?}");

    // But when another running job needs `install`, it runs, and `shard` still skips.
    input.planned.insert("lint".into(), "false".into());
    input
        .needs
        .entry("lint".into())
        .or_default()
        .insert("install".into());
    let plan = decide(&input);
    assert_eq!(skipped(&plan), ["shard"], "{plan:?}");
}

#[test]
fn an_after_job_another_running_job_needs_runs() {
    let mut input = trial(&[("build", "shard")]);
    input.planned.insert("build".into(), "false".into());
    input.planned.insert("report".into(), "false".into());
    input
        .needs
        .entry("report".into())
        .or_default()
        .insert("shard".into());
    let plan = decide(&input);
    assert!(skipped(&plan).is_empty(), "{plan:?}");
    assert_eq!(
        plan["shard"].reason,
        "passed before, but `report` needs it and runs"
    );
}

#[test]
fn rerun_all_force_and_schedule_still_run_after_jobs() {
    for change in [
        |l: &mut Lookups| l.run_attempt = 2,
        |l: &mut Lookups| l.force = true,
        |l: &mut Lookups| l.scheduled = true,
    ] {
        let mut input = trial(&[("build", "shard")]);
        change(&mut input);
        assert!(skipped(&decide(&input)).is_empty());
    }
}
