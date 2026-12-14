use super::*;
use std::collections::BTreeMap;

fn args(jobs: &[&str], planned: &[&str]) -> GateCheckArgs {
    GateCheckArgs {
        jobs: jobs.iter().map(|job| job.to_string()).collect(),
        planned: planned.iter().map(|job| job.to_string()).collect(),
        plan_of: Vec::new(),
    }
}

fn read(args: &GateCheckArgs, env: &[(&str, &str)]) -> Result<Vec<JobOutcome>> {
    let env: BTreeMap<&str, &str> = env.iter().copied().collect();
    outcomes(args, |name| env.get(name).map(|value| value.to_string()))
}

#[test]
fn each_job_reads_its_result_by_position_and_its_plan_by_name() {
    let args = args(&["lint=plan", "images=never:lint"], &["lint"]);
    let jobs = read(
        &args,
        &[
            ("CIGEN_GATE_RESULTS", "skipped,skipped"),
            ("CIGEN_GATE_PLANS", r#"{"lint":"skip","images":"skip"}"#),
        ],
    )
    .unwrap();
    assert_eq!(jobs[0].result, "skipped");
    assert_eq!(jobs[0].plan, "skip");
    assert_eq!(jobs[1].result, "skipped");
    // Not planned: it has no plan, whatever the object holds.
    assert_eq!(jobs[1].plan, "");
    assert!(jobs[0].planned && !jobs[1].planned);
    assert_eq!(jobs[1].rule.needs, ["lint"]);
    assert!(
        !report(&jobs, "success"),
        "images skipped after a plan skip, unexplained"
    );
}

/// A result list that doesn't match the jobs fails the check rather than pinning one job's
/// result on another.
#[test]
fn a_result_list_of_another_length_fails() {
    let args = args(&["a=plan", "b=plan"], &["a", "b"]);
    for results in ["success", "success,failure,success", ""] {
        let error = read(&args, &[("CIGEN_GATE_RESULTS", results)])
            .unwrap_err()
            .to_string();
        assert!(error.contains("2 jobs"), "{results}: {error}");
    }
}

#[test]
fn plans_that_arent_json_fail_and_no_plans_mean_no_plan() {
    let args = args(&["a=plan"], &["a"]);
    assert!(
        read(
            &args,
            &[
                ("CIGEN_GATE_RESULTS", "skipped"),
                ("CIGEN_GATE_PLANS", "a=skip")
            ]
        )
        .is_err()
    );
    let jobs = read(&args, &[("CIGEN_GATE_RESULTS", "skipped")]).unwrap();
    assert_eq!(jobs[0].plan, "");
    assert!(!report(&jobs, "success"), "a skip with no plan");
}

/// A stand-in reads its job's plan, and only through `--plan-of`.
#[test]
fn a_stand_in_reads_its_jobs_plan() {
    let mut args = args(&["a=plan", "a_stand_in=stand_in"], &["a"]);
    let env = [
        ("CIGEN_GATE_RESULTS", "skipped,success"),
        ("CIGEN_GATE_PLANS", r#"{"a":"skip"}"#),
    ];
    assert_eq!(read(&args, &env).unwrap()[1].plan, "");
    args.plan_of.push("a_stand_in=a".into());
    assert_eq!(read(&args, &env).unwrap()[1].plan, "skip");
    args.plan_of.push("nobody=a".into());
    assert!(read(&args, &env).is_err());
}

/// A value can't put a workflow command on a line of its own, or end the error's title.
#[test]
fn a_value_never_starts_a_workflow_command() {
    let args = args(&["lint=plan"], &["lint"]);
    let jobs = read(
        &args,
        &[
            ("CIGEN_GATE_RESULTS", "skipped\n::error::x"),
            (
                "CIGEN_GATE_PLANS",
                r#"{"lint":"run\n::add-mask::x\r\n::::error::y"}"#,
            ),
        ],
    )
    .unwrap();
    for value in [&jobs[0].plan, &jobs[0].result] {
        assert!(!value.contains('\n'), "{value:?}");
        assert!(!value.contains('\r'), "{value:?}");
        assert!(!value.contains("::"), "{value:?}");
    }
}

/// The reviewer's R7: a workflow's own `env:` may hold a plan for a job the planner leaves out.
/// Only `--planned` marks a job planned, so a failed planner still explains nothing for the
/// jobs after it.
#[test]
fn only_the_command_marks_a_job_planned() {
    let env = [
        ("CIGEN_GATE_RESULTS", "success,skipped"),
        ("CIGEN_GATE_PLANS", r#"{"other":"run"}"#),
    ];
    let jobs = read(&args(&["other=never", "c=never*:other"], &[]), &env).unwrap();
    assert!(!jobs[0].planned);
    assert!(
        !report(&jobs, "failure"),
        "c skipped with nothing planned before it"
    );
    let jobs = read(&args(&["other=never", "c=never*:other"], &["other"]), &env).unwrap();
    assert!(jobs[0].planned);
    assert!(report(&jobs, "failure"));
}

#[test]
fn a_planned_job_must_be_one_of_the_jobs() {
    assert!(
        read(
            &args(&["lint=plan"], &["lnt"]),
            &[("CIGEN_GATE_RESULTS", "success")]
        )
        .is_err()
    );
}

#[test]
fn a_malformed_job_is_an_error() {
    for job in ["lint", "lint=sometimes", "lint=any"] {
        assert!(
            read(&args(&[job], &[]), &[("CIGEN_GATE_RESULTS", "success")]).is_err(),
            "{job}"
        );
    }
}
