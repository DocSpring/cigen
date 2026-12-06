//! `cigen gate-check`: the last step of `cigen_gate` under GitHub's planner. It judges each job's
//! result against the skips cigen allowed it when it generated the workflow
//! (`cigen::gate`), and fails on a job that failed, was cancelled, or skipped for no reason a
//! skip may have. Each job's result and plan come from the environment, never the command line,
//! so nothing in them is ever parsed by a shell.

use anyhow::{Context, Result};
use cigen::gate::{JobOutcome, SkipRule, judge};
use clap::Args;

#[derive(Debug, Args)]
pub struct GateCheckArgs {
    /// A job the gate covers, with the skips it may have: `<name>=<any|plan|never>`. The n-th
    /// (from 0) reads its result from `CIGEN_GATE_RESULT_<n>` and its plan from
    /// `CIGEN_GATE_PLAN_<n>`. Repeat it for every job
    #[arg(long = "job", value_name = "NAME=RULE")]
    pub jobs: Vec<String>,
}

/// The jobs and their results, read from `--job` and `env`.
fn outcomes(args: &GateCheckArgs, env: impl Fn(&str) -> Option<String>) -> Result<Vec<JobOutcome>> {
    args.jobs
        .iter()
        .enumerate()
        .map(|(index, job)| {
            let (name, rule) = job
                .split_once('=')
                .with_context(|| format!("`--job {job}` should be `<name>=<rule>`"))?;
            let rule: SkipRule = rule.parse()?;
            Ok(JobOutcome {
                name: name.to_string(),
                rule,
                result: env(&format!("CIGEN_GATE_RESULT_{index}")).unwrap_or_default(),
                plan: env(&format!("CIGEN_GATE_PLAN_{index}")).unwrap_or_default(),
            })
        })
        .collect()
}

/// Prints each job's result and every problem, and returns whether the gate passes.
fn report(jobs: &[JobOutcome]) -> bool {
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
    let problems = judge(jobs);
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
    Ok(report(&jobs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn each_job_reads_its_result_and_plan_by_position() {
        let args = GateCheckArgs {
            jobs: vec!["lint=plan".into(), "images=never".into()],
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
        assert!(!report(&jobs), "images skipped unexplained");
    }

    #[test]
    fn a_malformed_job_is_an_error() {
        for job in ["lint", "lint=sometimes"] {
            let args = GateCheckArgs {
                jobs: vec![job.into()],
            };
            assert!(outcomes(&args, |_| None).is_err(), "{job}");
        }
    }
}
