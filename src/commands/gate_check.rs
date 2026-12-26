//! `cigen gate-check`: the last step of `cigen_gate` under GitHub's planner. It judges each job's
//! result against the skips cigen allowed it when it generated the workflow, and against what
//! happened to the jobs it needs (`cigen::gate`), and fails on a job that failed, was cancelled,
//! or skipped for no reason a skip may have. The jobs' results and plans come from the
//! environment, never the command line, so nothing in them is ever parsed by a shell.

use anyhow::{Context, Result};
use cigen::gate::{JobOutcome, JobRule, judge};
use clap::Args;

#[derive(Debug, Args)]
pub struct GateCheckArgs {
    /// A job the gate covers: `<name>=<rule>[*|!][:<need>,…]`, where the rule is `if`, `plan` or
    /// `never`, `*` means any skipped need explains its skip and `!` only a failed one, and the
    /// needs are the jobs it needs among those the gate covers. `CIGEN_GATE_RESULTS` holds the
    /// jobs' results, comma-separated, in this order; `CIGEN_GATE_PLANS` the plans, a JSON object
    /// by job. The planner's own result is `CIGEN_GATE_PLANNER`. Repeat it for every job
    #[arg(long = "job", value_name = "NAME=RULE")]
    pub jobs: Vec<String>,

    /// A job the planner plans, one of the `--job` names: it reads its plan, and a failed planner
    /// may explain the skips of jobs after it. Repeat it for every planned job
    #[arg(long = "planned", value_name = "NAME")]
    pub planned: Vec<String>,

    /// `<job>=<planned job>`: a `--job` that reads another job's plan (a stand-in reads its
    /// job's). Repeat it for each
    #[arg(long = "plan-of", value_name = "JOB=PLANNED")]
    pub plan_of: Vec<String>,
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
    let mut plan_of = std::collections::BTreeMap::new();
    for pair in &args.plan_of {
        let (job, planned) = pair
            .split_once('=')
            .with_context(|| format!("`--plan-of {pair}` should be `<job>=<planned job>`"))?;
        if !names.contains(&job) {
            anyhow::bail!("`--plan-of {pair}` names no `--job` {job}");
        }
        plan_of.insert(job, planned);
    }
    let results = env("CIGEN_GATE_RESULTS").unwrap_or_default();
    let results: Vec<&str> = results.split(',').collect();
    // A list that doesn't match the jobs could pin one job's result on another.
    if results.len() != args.jobs.len() {
        anyhow::bail!(
            "CIGEN_GATE_RESULTS holds {} results for {} jobs: regenerate the workflow with `cigen generate`",
            results.len(),
            args.jobs.len()
        );
    }
    // Each job's own `if` as the run evaluated it again (`cigen::gate::own`), in `--job` order:
    // `-` for none. Unset when no job's could be.
    let owns: Vec<Option<cigen::gate::OwnValues>> = match env("CIGEN_GATE_OWN") {
        None => vec![None; args.jobs.len()],
        Some(owns) => {
            let owns: Vec<&str> = owns.split(',').collect();
            if owns.len() != args.jobs.len() {
                anyhow::bail!(
                    "CIGEN_GATE_OWN holds {} values for {} jobs: regenerate the workflow with `cigen generate`",
                    owns.len(),
                    args.jobs.len()
                );
            }
            (owns.into_iter())
                .map(|own| match own.trim() {
                    "-" => Ok(None),
                    text => cigen::gate::OwnValues::parse(text)
                        .map(Some)
                        .with_context(|| {
                            format!(
                                "CIGEN_GATE_OWN holds `{}`, not `-` or three of `t` and `f`",
                                clean(text)
                            )
                        }),
                })
                .collect::<Result<_>>()?
        }
    };
    let plans = env("CIGEN_GATE_PLANS").unwrap_or_default();
    // No plans when the planner made none (it failed, or didn't run).
    let plans: std::collections::BTreeMap<String, String> = if plans.trim().is_empty() {
        Default::default()
    } else {
        serde_json::from_str(&plans).with_context(|| {
            format!(
                "CIGEN_GATE_PLANS isn't a JSON object of plans: {}",
                clean(&plans)
            )
        })?
    };
    args.jobs
        .iter()
        .zip(results)
        .zip(owns)
        .map(|((job, result), own)| {
            let (name, rule) = job
                .split_once('=')
                .with_context(|| format!("`--job {job}` should be `<name>=<rule>`"))?;
            let rule: JobRule = rule.parse()?;
            let planned = args.planned.iter().any(|planned| planned == name);
            // Only a planned job, or one that reads a planned job's plan, has a plan.
            let source = plan_of.get(name).copied().or(planned.then_some(name));
            let plan = source
                .and_then(|source| plans.get(source))
                .map(|plan| clean(plan))
                .unwrap_or_default();
            Ok(JobOutcome {
                name: name.to_string(),
                rule,
                result: clean(result),
                plan,
                planned,
                own,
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
#[path = "gate_check_tests.rs"]
mod tests;
