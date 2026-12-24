use super::*;

fn job(id: &str, needs: &[&str], condition: Option<&str>) -> JobDefinition {
    let mut job = JobDefinition {
        id: id.into(),
        config_id: id.into(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
        ..JobDefinition::default()
    };
    if let Some(condition) = condition {
        job.extra.insert("if".into(), format!("'{condition}'"));
    }
    job
}

fn outcome(name: &str, rule: &str, result: &str, plan: &str) -> JobOutcome {
    let rule: JobRule = rule.parse().unwrap();
    JobOutcome {
        name: name.into(),
        planned: rule.rule == SkipRule::Plan,
        rule,
        result: result.into(),
        plan: plan.into(),
        own: None,
    }
}

/// [`outcome`], planned or not, with its own `if` evaluated again in the run as `own` (`ttf`).
fn with_own(
    name: &str,
    rule: &str,
    result: &str,
    plan: &str,
    planned: bool,
    own: &str,
) -> JobOutcome {
    JobOutcome {
        planned,
        own: Some(crate::gate::OwnValues::parse(own).unwrap()),
        ..outcome(name, rule, result, plan)
    }
}

/// Known problem 50: a job whose own `if` may be false was excused whatever skipped it. With the
/// `if` evaluated again in the gate's run, only one that was false there explains the skip.
#[test]
fn an_own_if_explains_a_skip_only_when_it_was_false() {
    // Planned, with a `run` plan: something cigen generated skipped it.
    let deploy = |own: &str| with_own("deploy", "if", "skipped", "run", true, own);
    assert!(judged(&[deploy("fff")]).is_empty());
    let problems = judged(&[deploy("tff")]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("the plan for it was `run`")
            && problems[0].contains("its own `if` was true in this run"),
        "{problems:?}"
    );
    // A `skip` plan still explains it.
    assert!(judged(&[with_own("deploy", "if", "skipped", "skip", true, "tff")]).is_empty());
    // Not planned: nothing of its own explains it.
    assert_eq!(
        judged(&[with_own("notify", "if*", "skipped", "", false, "tff")]).len(),
        1
    );
    // Without a value (an `if` the gate can't evaluate again), as before.
    assert!(judged(&[outcome("deploy", "if", "skipped", "run")]).is_empty());
}

/// Known problem 50's second case: an `if` that may be true or false after a need skipped
/// (`success() || failure() || github.event_name == 'push'`). True after the skip, the job runs
/// past it, so the need's skip explains nothing.
#[test]
fn an_own_if_true_after_a_skipped_need_runs_past_it() {
    let build = outcome("build", "if", "skipped", "");
    let report = |own: &str| with_own("report", "if*:build", "skipped", "", false, own);
    assert!(judged(&[build.clone(), report("tff")]).is_empty());
    let problems = judged(&[build, report("ttf")]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`report` was skipped"), "{problems:?}");
}

/// The case the run's needs gave the job decides: an `if` false with every need passed but true
/// after a skipped one (`!success() && github.ref == 'refs/heads/main'`) explains no skip in a
/// run where a need skipped, and one false there explains it whatever it is otherwise.
#[test]
fn the_case_the_needs_gave_decides_the_own_if() {
    let skipped = outcome("build", "plan", "skipped", "skip");
    let passed = outcome("build", "plan", "success", "run");
    let failed = outcome("build", "plan", "failure", "run");
    let deploy = |own: &str| with_own("deploy", "if:build", "skipped", "run", true, own);
    // True after the skip: nothing explains it (a `skip` plan of a need explains nothing for a
    // guarded job's own skip, as `build`'s plan skip isn't an `if`).
    let problems = judged(&[skipped.clone(), deploy("ftf")]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`deploy` was skipped"), "{problems:?}");
    // False after the skip: its `if` explains it, though it was true with every need passed.
    assert!(judged(&[skipped, deploy("tff")]).is_empty());
    // Every need passed: the first letter decides.
    assert!(judged(&[passed.clone(), deploy("ftf")]).is_empty());
    assert_eq!(judged(&[passed, deploy("tff")]).len(), 1);
    // A failed need fails the gate through it, and its letter is the third.
    let problems = judged(&[failed, deploy("fft")]);
    assert_eq!(problems, ["`build` failed"], "{problems:?}");
}

/// Known problem 50's third case: a failed planner explained the skip of a job whose own `if`
/// runs it past skipped jobs, though `always()` and `!cancelled()` run it then anyway.
#[test]
fn a_failed_planner_explains_no_skip_of_a_job_its_if_runs_anyway() {
    let build = outcome("build", "plan", "success", "");
    let notify = |own: &str| with_own("notify", "never!:build", "skipped", "", false, own);
    // `!failure()`: false after a failure, so the failed planner skips it.
    assert!(judge(&[build.clone(), notify("ttf")], "failure").is_empty());
    // `always()`: it runs anyway.
    assert_eq!(judge(&[build.clone(), notify("ttt")], "failure").len(), 1);
    // Without a value, as before.
    let unknown = outcome("notify", "never!:build", "skipped", "");
    assert!(judge(&[build, unknown], "failure").is_empty());
}

/// The gate's judgement of a run whose planner succeeded.
fn judged(jobs: &[JobOutcome]) -> Vec<String> {
    judge(jobs, "success")
}

#[test]
fn each_job_gets_the_rule_its_own_if_and_the_plan_give_it_and_its_needs() {
    let jobs = [
        job("lint", &[], None),
        job("build", &["lint"], Some("success()")),
        job(
            "deploy",
            &["build", "other_workflow"],
            Some("github.ref == ''refs/heads/main''"),
        ),
        job("notify", &["deploy"], None),
        job("images", &["lint"], None),
        job("always", &[], Some("true")),
    ];
    let planned = BTreeSet::from(["lint", "build"]);
    let rules = skip_rules(&jobs, &planned).unwrap();
    let rule = |id: &str| rules[id].to_string();
    assert_eq!(rule("lint"), "plan");
    // `success()` only says what GitHub's implicit one would.
    assert_eq!(rule("build"), "plan:lint");
    // A need outside the gate's jobs is left out.
    assert_eq!(rule("deploy"), "if:build");
    // A conditional need no longer makes a job's own rule: the run decides.
    assert_eq!(rule("notify"), "never:deploy");
    assert_eq!(rule("images"), "never:lint");
    // No planned job before it: it keeps GitHub's own `success()`.
    assert_eq!(rule("always"), "never*");
}

/// `always()`, `!cancelled()` and the rest can't be false while the run goes on, alone or joined
/// by `&&`, in or out of `${{ }}`: they explain no skip.
#[test]
fn an_if_of_status_functions_only_never_explains_a_skip() {
    for condition in [
        "always()",
        "${{ always() }}",
        "!cancelled()",
        "${{ !cancelled() && success() }}",
        "Always()",
        "!failure()",
    ] {
        let rules = skip_rules(&[job("cleanup", &[], Some(condition))], &BTreeSet::new()).unwrap();
        assert_eq!(rules["cleanup"].rule, SkipRule::Never, "{condition}");
    }
    for condition in [
        "always() && github.ref == ''refs/heads/main''",
        "github.actor != ''dependabot[bot]''",
        "false",
    ] {
        let rules = skip_rules(&[job("deploy", &[], Some(condition))], &BTreeSet::new()).unwrap();
        assert_eq!(rules["deploy"].rule, SkipRule::If, "{condition}");
    }
}

#[test]
fn a_skip_the_rules_explain_passes() {
    let run = [
        outcome("lint", "plan", "skipped", "skip"),
        outcome("deploy", "if", "skipped", ""),
        outcome("notify", "never:deploy", "skipped", ""),
        outcome("report", "never:notify", "skipped", ""),
        outcome("images", "never:lint", "success", ""),
    ];
    assert_eq!(judged(&run), Vec::<String>::new());
}

/// A job after one with its own `if` may skip only when that job did skip: when the `if` was
/// true and it ran, the job after it should have run too.
#[test]
fn a_skip_after_a_conditional_job_that_ran_fails_the_gate() {
    let problems = judged(&[
        outcome("deploy", "if", "success", ""),
        outcome("notify", "never:deploy", "skipped", ""),
    ]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`notify` was skipped, but it should have run"));
}

/// A need its plan skipped explains nothing: the jobs after it still run.
#[test]
fn a_skip_after_a_need_the_plan_skipped_fails_the_gate() {
    let problems = judged(&[
        outcome("lint", "plan", "skipped", "skip"),
        outcome("images", "never:lint", "skipped", ""),
    ]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`images` was skipped"));
    assert!(problems[0].contains("the planner leaves it out"));
}

#[test]
fn a_planned_job_skipped_without_a_skip_plan_fails_the_gate() {
    for plan in ["run", ""] {
        let problems = judged(&[outcome("lint", "plan", "skipped", plan)]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("`lint` was skipped, but it should have run"));
    }
}

/// GitHub compares strings case-insensitively, and so does the gate.
#[test]
fn plans_and_results_compare_case_insensitively() {
    let run = [
        outcome("lint", "plan", "Skipped", "SKIP"),
        outcome("images", "never", "SUCCESS", ""),
    ];
    assert_eq!(judged(&run), Vec::<String>::new());
}

/// A failed need fails the gate and explains the skips behind it, however far down; a skip it
/// doesn't explain is still reported beside the failure.
#[test]
fn a_failed_need_explains_only_the_skips_behind_it() {
    let problems = judged(&[
        outcome("lint", "plan", "failure", "run"),
        outcome("images", "never:lint", "skipped", ""),
        outcome("deploy", "never:images", "skipped", ""),
        outcome("other", "never", "skipped", ""),
    ]);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert_eq!(problems[0], "`lint` failed");
    assert!(problems[1].contains("`other` was skipped"), "{problems:?}");
    let problems = judged(&[
        outcome("lint", "plan", "cancelled", "run"),
        outcome("images", "never:lint", "skipped", ""),
    ]);
    assert_eq!(problems, ["`lint` was cancelled"]);
}

#[test]
fn a_result_the_gate_doesnt_know_fails_it() {
    for result in ["", "neutral"] {
        let problems = judged(&[outcome("lint", "if", result, "")]);
        assert_eq!(problems.len(), 1, "{result}: {problems:?}");
        assert!(problems[0].contains("a result the gate doesn't know"));
    }
}

/// Needs in a cycle can't explain each other.
#[test]
fn needs_in_a_cycle_explain_nothing() {
    let problems = judged(&[
        outcome("a", "never:b", "skipped", ""),
        outcome("b", "never:a", "skipped", ""),
    ]);
    assert_eq!(problems.len(), 2, "{problems:?}");
}

#[test]
fn rules_round_trip_through_their_names() {
    for rule in [SkipRule::If, SkipRule::Plan, SkipRule::Never] {
        assert_eq!(rule.as_str().parse::<SkipRule>().unwrap(), rule);
    }
    assert!("maybe".parse::<SkipRule>().is_err());
    assert!("any".parse::<SkipRule>().is_err());
    for text in [
        "never",
        "if:build",
        "plan:a,b",
        "never*:a",
        "plan!:a,b",
        "if!",
    ] {
        assert_eq!(text.parse::<JobRule>().unwrap().to_string(), text);
    }
    assert!("sometimes:a".parse::<JobRule>().is_err());
    assert!("never?:a".parse::<JobRule>().is_err());
}

/// How a job's own `if` treats its needs' skips decides its rule. One still true when a need
/// skipped (`always()`, `!cancelled()`, `!failure()`) runs whatever its needs did: only a failed
/// need explains its skip (`!`). One that's false then skips with its needs: a job the planner
/// gives need clauses (`success()`, `true`) skips only for a need's `if` or failure; one that
/// keeps its own `if` (it calls `failure()`, `always()` or `cancelled()`) skips for any skipped
/// need, one its plan skipped too (`*`).
#[test]
fn a_jobs_rule_says_which_of_its_needs_skips_explain_its_own() {
    let rule = |condition: &str| {
        // After a planned job, so a job that doesn't decide for itself gets the planner's guard.
        let jobs = [
            job("lint", &[], None),
            job(
                "deploy",
                &["lint"],
                Some("github.ref == ''refs/heads/main''"),
            ),
            job("cleanup", &["deploy"], Some(condition)),
        ];
        skip_rules(&jobs, &BTreeSet::from(["lint"])).unwrap()["cleanup"].to_string()
    };
    for condition in [
        "always()",
        "${{ always() }}",
        "(always())",
        "!cancelled()",
        "!failure()",
        "${{ !cancelled() && !failure() }}",
        "always() || github.ref == ''refs/heads/main''",
        "always() || (a1 && a2 && a3 && a4 && a5 && a6 && a7 && a8 && a9 && a10 && a11 && a12 && a13)",
    ] {
        assert_eq!(rule(condition), "never!:deploy", "{condition}");
    }
    // `failure()` in a string calls nothing: GitHub's implicit `success()` applies.
    for condition in [
        "success()",
        "(success())",
        "true",
        "true || github.ref == ''failure()''",
    ] {
        assert_eq!(rule(condition), "never:deploy", "{condition}");
    }
    for condition in [
        "success() || failure()",
        "always() && success()",
        "!cancelled() && success()",
    ] {
        assert_eq!(rule(condition), "never*:deploy", "{condition}");
    }
    for condition in [
        "failure()",
        "cancelled()",
        "!cancelled() && github.ref == ''refs/heads/main''",
    ] {
        // Its `if` decides for itself, so the planner doesn't guard it: true in the run, it
        // reads its needs as GitHub does (`*`).
        assert_eq!(rule(condition), "if*:deploy", "{condition}");
    }
    for condition in [
        "false",
        "a1 && a2 && a3 && a4 && a5 && a6 && a7 && a8 && a9 && a10 && a11 && a12 && a13",
        "!(github.ref) == ''x''",
    ] {
        // After a planned job, the planner guards it: its direct needs only.
        assert_eq!(rule(condition), "if:deploy", "{condition}");
    }
}

/// An `if` the gate can't judge is a config error, never a guess: a status function inside an
/// operand it can't see into (`failure() == false`), or one it can't parse.
#[test]
fn an_if_the_gate_cant_judge_is_an_error() {
    for (condition, says) in [
        (
            "failure() == false",
            "write its status functions as conditions of their own",
        ),
        (
            "contains(success(), ''x'')",
            "write its status functions as conditions of their own",
        ),
        ("(always()", "check its parentheses and quotes"),
        ("always() &&", "check its parentheses and quotes"),
        (
            "always() & github.ref == ''x''",
            "never a single `&` or `|`",
        ),
        ("github.ref == ''a|b'' | true", "never a single `&` or `|`"),
    ] {
        let jobs = [job("cleanup", &[], Some(condition))];
        let error = format!("{:#}", skip_rules(&jobs, &BTreeSet::new()).unwrap_err());
        assert!(error.contains("cleanup"), "{condition}: {error}");
        assert!(error.contains(says), "{condition}: {error}");
    }
    // A `|` in a string, and `&&` inside a call, are fine.
    let jobs = [job(
        "report",
        &[],
        Some("github.ref == ''a|b'' || contains(x, a && b)"),
    )];
    assert!(skip_rules(&jobs, &BTreeSet::new()).is_ok());
}

/// A job that keeps its own `if` skips with a need its plan skipped: `success()` is false then.
/// Any other job runs after one (the planner's need clauses take a `skip` plan as a pass).
#[test]
fn a_need_the_plan_skipped_explains_only_a_job_that_keeps_its_own_if() {
    let run = |rule: &str| {
        judged(&[
            outcome("lint", "plan", "skipped", "skip"),
            outcome("report", rule, "skipped", ""),
        ])
    };
    assert_eq!(run("never*:lint"), Vec::<String>::new());
    assert_eq!(run("never:lint").len(), 1);
    assert_eq!(run("never!:lint").len(), 1);
}

/// A job that runs past skipped needs skips behind a failed one (`!failure()`): explained, the
/// gate fails through the failure alone.
#[test]
fn a_job_that_runs_past_skipped_needs_may_skip_behind_a_failure() {
    let problems = judged(&[
        outcome("lint", "plan", "failure", "run"),
        outcome("report", "never!:lint", "skipped", ""),
    ]);
    assert_eq!(problems, ["`lint` failed"]);
}

/// The run the reviewer found: `deploy` skipped for its own `if`, and `cleanup` (`always()`)
/// should have run anyway. With its rule listing no needs, its skip is unexplained.
#[test]
fn a_skip_of_a_job_that_runs_past_skipped_needs_fails_the_gate() {
    let jobs = [
        job("deploy", &[], Some("github.ref == ''refs/heads/main''")),
        job("cleanup", &["deploy"], Some("always()")),
    ];
    let rules = skip_rules(&jobs, &BTreeSet::new()).unwrap();
    let run = [
        outcome("deploy", &rules["deploy"].to_string(), "skipped", ""),
        outcome("cleanup", &rules["cleanup"].to_string(), "skipped", ""),
    ];
    let problems = judged(&run);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("`cleanup` was skipped"),
        "{problems:?}"
    );
}

/// GitHub's own `success()` reads every job further up, not only the job's needs: a job the
/// planner doesn't guard skips after a skip anywhere up its chain, even one past an `always()`
/// job that ran. The reviewer's P25: `deploy` (main only), then `notify` (`always()`), then
/// `after`, with nothing planned before them.
#[test]
fn an_unguarded_job_skips_with_any_job_further_up() {
    let jobs = [
        job("lint", &[], None),
        job("deploy", &[], Some("github.ref == ''refs/heads/main''")),
        job("notify", &["deploy"], Some("always()")),
        job("after", &["notify"], None),
        job("test", &["lint"], None),
    ];
    let rules = skip_rules(&jobs, &BTreeSet::from(["lint"])).unwrap();
    let rule = |id: &str| rules[id].to_string();
    assert_eq!(rule("after"), "never*:notify");
    assert_eq!(rule("notify"), "never!:deploy");
    // A job after a planned one gets the planner's need clauses, which read only its needs.
    assert_eq!(rule("test"), "never:lint");
    let run = |deploy: &str| {
        judged(&[
            outcome("deploy", &rule("deploy"), deploy, ""),
            outcome("notify", &rule("notify"), "success", ""),
            outcome("after", &rule("after"), "skipped", ""),
        ])
    };
    assert_eq!(run("skipped"), Vec::<String>::new());
    assert_eq!(run("success").len(), 1);
}

/// The reviewer's v8 and P20: `lint`'s plan skipped it, `build` (`always()`) ran, and `report`
/// (`success() || failure()`) skipped for the skip two jobs up.
#[test]
fn a_job_that_keeps_its_own_if_skips_with_a_plan_skip_further_up() {
    let problems = judged(&[
        outcome("lint", "plan", "skipped", "skip"),
        outcome("build", "never!:lint", "success", ""),
        outcome("report", "never*:build", "skipped", ""),
    ]);
    assert_eq!(problems, Vec::<String>::new());
    let problems = judged(&[
        outcome("lint", "plan", "success", "run"),
        outcome("build", "never!:lint", "success", ""),
        outcome("report", "never*:build", "skipped", ""),
    ]);
    assert_eq!(problems.len(), 1, "{problems:?}");
}

/// The reviewer's Q5: the planner crashed, so GitHub's `failure()` and `success()` are false for
/// every job after a planned one. `cleanup` (`!failure()`) and `report` (`!cancelled() &&
/// success()`) skip, and the planner's failure explains it without failing the gate.
#[test]
fn a_failed_planner_explains_the_skips_of_jobs_that_read_it() {
    let jobs = [
        job("lint", &[], None),
        job("cleanup", &["lint"], Some("!failure()")),
        job("report", &["lint"], Some("!cancelled() && success()")),
        job("other", &[], None),
        job("unplanned", &["other"], Some("!failure()")),
    ];
    let rules = skip_rules(&jobs, &BTreeSet::from(["lint"])).unwrap();
    let rule = |id: &str| rules[id].to_string();
    assert_eq!(rule("cleanup"), "never!:lint");
    assert_eq!(rule("report"), "never*:lint");
    let run = |unplanned: &str| {
        vec![
            outcome("lint", &rule("lint"), "success", ""),
            outcome("cleanup", &rule("cleanup"), "skipped", ""),
            outcome("report", &rule("report"), "skipped", ""),
            outcome("other", &rule("other"), "success", ""),
            outcome("unplanned", &rule("unplanned"), unplanned, ""),
        ]
    };
    assert_eq!(judge(&run("success"), "failure"), Vec::<String>::new());
    // With the planner fine, nothing explains them.
    assert_eq!(judge(&run("success"), "success").len(), 2);
    // Nor when the gate wasn't told the planner's result.
    assert_eq!(judge(&run("success"), "").len(), 2);
    // `failure()` is false after a cancelled planner: only `report` skips for it.
    let problems = judge(&run("success"), "cancelled");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`cleanup`"), "{problems:?}");
    // A job with no planned job up its chain doesn't read the planner.
    let problems = judge(&run("skipped"), "failure");
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`unplanned`"), "{problems:?}");
}
