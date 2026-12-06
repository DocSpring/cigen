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

fn outcome(name: &str, rule: SkipRule, result: &str, plan: &str) -> JobOutcome {
    JobOutcome {
        name: name.into(),
        rule,
        result: result.into(),
        plan: plan.into(),
    }
}

#[test]
fn each_job_gets_the_rule_its_own_if_its_needs_and_the_plan_give_it() {
    let jobs = [
        job("lint", &[], None),
        job("build", &["lint"], Some("success()")),
        job(
            "deploy",
            &["build"],
            Some("github.ref == ''refs/heads/main''"),
        ),
        job("notify", &["deploy"], None),
        job("images", &["lint"], None),
        job("always", &[], Some("true")),
    ];
    let planned = BTreeSet::from(["lint", "build"]);
    let rules = skip_rules(&jobs, &planned).unwrap();
    let rule = |id: &str| rules[id];
    assert_eq!(rule("lint"), SkipRule::Plan);
    // `success()` only says what GitHub's implicit one would.
    assert_eq!(rule("build"), SkipRule::Plan);
    assert_eq!(rule("deploy"), SkipRule::Any);
    assert_eq!(rule("notify"), SkipRule::Any, "it needs a conditional job");
    assert_eq!(rule("images"), SkipRule::Never);
    assert_eq!(rule("always"), SkipRule::Never);
}

#[test]
fn a_skip_the_rules_explain_passes() {
    let run = [
        outcome("lint", SkipRule::Plan, "skipped", "skip"),
        outcome("deploy", SkipRule::Any, "skipped", ""),
        outcome("images", SkipRule::Never, "success", ""),
    ];
    assert_eq!(judge(&run), Vec::<String>::new());
}

#[test]
fn a_planned_job_skipped_without_a_skip_plan_fails_the_gate() {
    for plan in ["run", ""] {
        let problems = judge(&[outcome("lint", SkipRule::Plan, "skipped", plan)]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("`lint` was skipped, but it should have run"));
    }
}

#[test]
fn a_left_out_job_that_skipped_fails_the_gate() {
    let problems = judge(&[
        outcome("lint", SkipRule::Plan, "skipped", "skip"),
        outcome("images", SkipRule::Never, "skipped", ""),
    ]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`images` was skipped"));
    assert!(problems[0].contains("the planner leaves it out"));
}

#[test]
fn a_failed_need_fails_the_gate_and_explains_the_skips_behind_it() {
    let problems = judge(&[
        outcome("lint", SkipRule::Plan, "failure", "run"),
        outcome("images", SkipRule::Never, "skipped", ""),
    ]);
    assert_eq!(problems, ["`lint` failed"]);
    let problems = judge(&[outcome("lint", SkipRule::Plan, "cancelled", "run")]);
    assert_eq!(problems, ["`lint` was cancelled"]);
}

#[test]
fn a_result_the_gate_doesnt_know_fails_it() {
    for result in ["", "neutral"] {
        let problems = judge(&[outcome("lint", SkipRule::Any, result, "")]);
        assert_eq!(problems.len(), 1, "{result}: {problems:?}");
        assert!(problems[0].contains("a result the gate doesn't know"));
    }
}

#[test]
fn rules_round_trip_through_their_names() {
    for rule in [SkipRule::Any, SkipRule::Plan, SkipRule::Never] {
        assert_eq!(rule.as_str().parse::<SkipRule>().unwrap(), rule);
    }
    assert!("maybe".parse::<SkipRule>().is_err());
}
