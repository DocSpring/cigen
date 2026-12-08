//! The closure over restored edges: a need whose `artifacts:` a running job restores may skip.
use super::*;

/// `setup` → `build` → `test`, where `build` and `setup` passed and `test` didn't.
fn chain(restores: &[(&str, &str)]) -> Lookups {
    let mut lookups = Lookups {
        planned: [("setup", "true"), ("build", "true"), ("test", "false")]
            .into_iter()
            .map(|(job, hit)| (job.to_string(), hit.to_string()))
            .collect(),
        run_attempt: 1,
        ..Lookups::default()
    };
    for (job, need) in [("build", "setup"), ("test", "build")] {
        lookups
            .needs
            .entry(job.into())
            .or_default()
            .insert(need.into());
    }
    lookups.restores = restores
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
fn a_need_whose_artifacts_a_running_job_restores_still_skips() {
    let plan = decide(&chain(&[("test", "build")]));
    // Nothing running needs `setup` once `build` skips, so it skips too.
    assert_eq!(skipped(&plan), ["build", "setup"]);
    assert_eq!(
        plan["build"].reason,
        "passed before with this hash; `test` restores its `artifacts:` from that pass"
    );
    // Without the restore, `test` needs `build`, which needs `setup`: all three run.
    assert!(skipped(&decide(&chain(&[]))).is_empty());
}

#[test]
fn another_running_job_that_needs_it_still_runs_it() {
    let mut input = chain(&[("test", "build")]);
    input.planned.insert("lint".into(), "false".into());
    input
        .needs
        .entry("lint".into())
        .or_default()
        .insert("build".into());
    let plan = decide(&input);
    assert!(skipped(&plan).is_empty(), "{plan:?}");
    assert_eq!(
        plan["build"].reason,
        "passed before, but `lint` needs it and runs"
    );
}

#[test]
fn a_restored_need_with_no_pass_or_on_a_rerun_runs() {
    let mut input = chain(&[("test", "build")]);
    input.planned.insert("build".into(), "false".into());
    assert_eq!(skipped(&decide(&input)), Vec::<&str>::new());
    let mut input = chain(&[("test", "build")]);
    input.run_attempt = 2;
    assert!(skipped(&decide(&input)).is_empty());
}

#[test]
fn a_restored_edge_must_be_an_edge() {
    let input = chain(&[]);
    let error = super::super::lookups::needed_edges(&input, &["test=setup".into()], "restores")
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "`--restores test=setup` isn't also given as `--needs test=setup`"
    );
    let edges =
        super::super::lookups::needed_edges(&input, &["test=build".into()], "restores").unwrap();
    assert_eq!(edges.len(), 1);
}

/// Over every combination of hits: with no restored edge the plan is what the lookups alone give
/// (each job skips only when it and everything that needs it passed), and a restored edge only
/// ever turns runs into skips, for the restored need and what only it needs.
#[test]
fn a_restored_edge_only_lets_the_need_and_its_upstream_skip() {
    for bits in 0..8u8 {
        let hit = |bit: u8| if bits & bit != 0 { "true" } else { "false" };
        let mut without = chain(&[]);
        let mut with = chain(&[("test", "build")]);
        for input in [&mut without, &mut with] {
            for (job, bit) in [("setup", 1), ("build", 2), ("test", 4)] {
                input.planned.insert(job.into(), hit(bit).into());
            }
        }
        let plain = decide(&without);
        // Without the restore a job skips only when it and every job that needs it passed.
        let test = bits & 4 != 0;
        let build = bits & 2 != 0 && test;
        let setup = bits & 1 != 0 && build;
        let expected: Vec<&str> = [("build", build), ("setup", setup), ("test", test)]
            .into_iter()
            .filter_map(|(job, skips)| skips.then_some(job))
            .collect();
        assert_eq!(skipped(&plain), expected, "hits {bits:03b}");
        let restored = decide(&with);
        for job in skipped(&plain) {
            assert!(
                restored[job].skip,
                "hits {bits:03b}: `{job}` ran with the restore"
            );
        }
        for job in skipped(&restored) {
            assert!(
                plain[job].skip || job == "build" || job == "setup",
                "hits {bits:03b}: `{job}` skipped only with the restore"
            );
        }
        assert_eq!(restored["test"], plain["test"], "hits {bits:03b}");
        if bits == 0b011 {
            // `setup` and `build` passed, `test` didn't: the restore lets both skip.
            assert_eq!(skipped(&restored), ["build", "setup"]);
        }
    }
}

/// A need left out of the plan because its own `if` decides for itself runs whenever its `if`
/// says so: a job that restores it doesn't make it run, any more than one with it in `after`.
#[test]
fn a_restored_need_that_decides_itself_makes_nothing_run() {
    let mut input = chain(&[]);
    input.planned.remove("build");
    input.restores.insert(("test".into(), "build".into()));
    assert_eq!(skipped(&decide(&input)), ["setup"]);
    input.restores.clear();
    assert!(skipped(&decide(&input)).is_empty());
}

/// A job in one running job's `after` that another restores gets both reasons.
#[test]
fn after_and_restored_reasons_are_named_apart() {
    let mut input = chain(&[("test", "build")]);
    input.planned.insert("lint".into(), "false".into());
    input
        .needs
        .entry("lint".into())
        .or_default()
        .insert("build".into());
    input.after.insert(("lint".into(), "build".into()));
    let plan = decide(&input);
    assert_eq!(
        plan["build"].reason,
        "passed before with this hash; `build` is in `lint`'s `after`: `lint` consumes nothing \
         from it; `test` restores its `artifacts:` from that pass"
    );
}
