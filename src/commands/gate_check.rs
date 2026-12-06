//! `cigen gate-check`: the last step of `cigen_gate` under GitHub's planner. It judges each job's
//! result against the skips cigen allowed it when it generated the workflow, and against what
//! happened to the jobs it needs (`cigen::gate`), and fails on a job that failed, was cancelled,
//! or skipped for no reason a skip may have. Each job's result and plan come from the
//! environment, never the command line, so nothing in them is ever parsed by a shell.

use anyhow::{Context, Result};
use cigen::gate::{JobOutcome, JobRule, judge};
use clap::Args;

#[derive(Debug, Args)]
pub struct GateCheckArgs {
    /// A job the gate covers: `<name>=<rule>[*|!][:<need>,…]`, where the rule is `if`, `plan` or
    /// `never`, `*` means any skipped need explains its skip and `!` only a failed one, and the
    /// needs are the jobs it needs among those the gate covers. The n-th (from 0)
    /// reads its result from `CIGEN_GATE_RESULT_<n>` and its plan from `CIGEN_GATE_PLAN_<n>`.
    /// The planner's own result is `CIGEN_GATE_PLANNER`. Repeat it for every job
    #[arg(long = "job", value_name = "NAME=RULE")]
    pub jobs: Vec<String>,

    /// A job the planner plans, one of the `--job` names: a failed planner may explain the skips
    /// of jobs after it. Repeat it for every planned job
    #[arg(long = "planned", value_name = "NAME")]
    pub planned: Vec<String>,
}

/// A value from the environment as the check prints it: on one line, and never with `::`, so it
/// can't start or end a workflow command (`::error::`, `::add-mask::`) in the step's log.
fn clean(value: &str) -> String {
    let mut text: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    while text.contains("::") {
        text = text.replace("::", ":");
    }
    text.trim().to_string()
}

/// The jobs and their results, read from `--job` and `env`.
fn outcomes(args: &GateCheckArgs, env: impl Fn(&str) -> Option<String>) -> Result<Vec<JobOutcome>> {
    let names: Vec<&str> = args
        .jobs
        .iter()
        .map(|job| job.split_once('=').map_or(job.as_str(), |(name, _)| name))
        .collect();
    if let Some(unknown) = args
        .planned
        .iter()
        .find(|name| !names.contains(&name.as_str()))
    {
        anyhow::bail!("`--planned {unknown}` names no `--job`");
    }
    args.jobs
        .iter()
        .enumerate()
        .map(|(index, job)| {
            let (name, rule) = job
                .split_once('=')
                .with_context(|| format!("`--job {job}` should be `<name>=<rule>`"))?;
            let rule: JobRule = rule.parse()?;
            let read = |variable: String| clean(&env(&variable).unwrap_or_default());
            Ok(JobOutcome {
                name: name.to_string(),
                rule,
                result: read(format!("CIGEN_GATE_RESULT_{index}")),
                plan: read(format!("CIGEN_GATE_PLAN_{index}")),
                planned: args.planned.iter().any(|planned| planned == name),
            })
        })
        .collect()
}

/// Prints each job's result and every problem, and returns whether the gate passes. `planner`
/// is the planner's result: its failure fails no job, but explains the skips it causes.
fn report(jobs: &[JobOutcome], planner: &str) -> bool {
    for job in jobs {
        let result = if job.result.is_empty() {
            "(none)"
        } else {
            &job.result
        };
        if job.plan.is_empty() {
            println!("{}: {result}", job.name);
        } else {
            println!("{}: {result} (plan: {})", job.name, job.plan);
        }
    }
    let problems = judge(jobs, planner);
    for problem in &problems {
        println!("::error title=cigen gate::{problem}");
    }
    problems.is_empty()
}

pub fn gate_check_command(args: GateCheckArgs) -> Result<bool> {
    if args.jobs.is_empty() {
        anyhow::bail!("no `--job`: the gate has no jobs to check");
    }
    let jobs = outcomes(&args, |name| std::env::var(name).ok())?;
    let planner = clean(&std::env::var("CIGEN_GATE_PLANNER").unwrap_or_default());
    Ok(report(&jobs, &planner))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn each_job_reads_its_result_and_plan_by_position() {
        let args = GateCheckArgs {
            jobs: vec!["lint=plan".into(), "images=never:lint".into()],
            planned: vec!["lint".into()],
        };
        let env = BTreeMap::from([
            ("CIGEN_GATE_RESULT_0", "skipped"),
            ("CIGEN_GATE_PLAN_0", "skip"),
            ("CIGEN_GATE_RESULT_1", "skipped"),
        ]);
        let jobs = outcomes(&args, |name| env.get(name).map(|value| value.to_string())).unwrap();
        assert_eq!(jobs[0].result, "skipped");
        assert_eq!(jobs[0].plan, "skip");
        assert_eq!(jobs[1].result, "skipped");
        assert_eq!(jobs[1].plan, "");
        assert!(jobs[0].planned && !jobs[1].planned);
        assert_eq!(jobs[1].rule.needs, ["lint"]);
        assert!(
            !report(&jobs, "success"),
            "images skipped after a plan skip, unexplained"
        );
    }

    /// A value can't put a workflow command on a line of its own, or end the error's title.
    #[test]
    fn a_value_never_starts_a_workflow_command() {
        let args = GateCheckArgs {
            jobs: vec!["lint=plan".into()],
            planned: Vec::new(),
        };
        let env = BTreeMap::from([
            ("CIGEN_GATE_RESULT_0", "skipped"),
            ("CIGEN_GATE_PLAN_0", "run\n::add-mask::x\r\n::::error::y"),
        ]);
        let jobs = outcomes(&args, |name| env.get(name).map(|value| value.to_string())).unwrap();
        assert!(!jobs[0].plan.contains('\n'), "{:?}", jobs[0].plan);
        assert!(!jobs[0].plan.contains('\r'), "{:?}", jobs[0].plan);
        assert!(!jobs[0].plan.contains("::"), "{:?}", jobs[0].plan);
    }

    /// The reviewer's R7: a workflow's own `env:` may set `CIGEN_GATE_PLAN_<n>` for a job the
    /// planner leaves out. Only `--planned` marks a job planned, so a failed planner still
    /// explains nothing for the jobs after it.
    #[test]
    fn only_the_command_marks_a_job_planned() {
        let args = GateCheckArgs {
            jobs: vec!["other=never".into(), "c=never*:other".into()],
            planned: Vec::new(),
        };
        let env = BTreeMap::from([
            ("CIGEN_GATE_RESULT_0", "success"),
            ("CIGEN_GATE_PLAN_0", "run"),
            ("CIGEN_GATE_RESULT_1", "skipped"),
        ]);
        let jobs = outcomes(&args, |name| env.get(name).map(|value| value.to_string())).unwrap();
        assert!(!jobs[0].planned);
        assert!(
            !report(&jobs, "failure"),
            "c skipped with nothing planned before it"
        );
        let args = GateCheckArgs {
            planned: vec!["other".into()],
            ..args
        };
        let jobs = outcomes(&args, |name| env.get(name).map(|value| value.to_string())).unwrap();
        assert!(jobs[0].planned);
        assert!(report(&jobs, "failure"));
    }

    #[test]
    fn a_planned_job_must_be_one_of_the_jobs() {
        let args = GateCheckArgs {
            jobs: vec!["lint=plan".into()],
            planned: vec!["lnt".into()],
        };
        assert!(outcomes(&args, |_| None).is_err());
    }

    #[test]
    fn a_malformed_job_is_an_error() {
        for job in ["lint", "lint=sometimes", "lint=any"] {
            let args = GateCheckArgs {
                jobs: vec![job.into()],
                planned: Vec::new(),
            };
            assert!(outcomes(&args, |_| None).is_err(), "{job}");
        }
    }
}
