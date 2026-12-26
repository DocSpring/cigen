//! Which expression runners each hash step can evaluate (STATUS known problem 46, #1015,
//! #1019). A runner every job can evaluate alike (it reads only `github`, `vars` and `inputs`,
//! and no job with an `environment` covers one reading `vars`) is shared: every hash step, the
//! planner's included, passes what it resolved to. Any other expression runner is separate:
//! only its own job can evaluate it, so that job publishes the value as a job output
//! (`cigen_runs_on_<n>`), and every job whose hash covers it reads the output from a direct
//! need and publishes it again for the jobs that need it. The planner runs before any of them,
//! so it leaves those jobs out ([`NEEDS_SEPARATE_RUNNER`]).

use super::install::{expression_runner_values, runner_reads_vars, runs_on_value};
use super::producers::needs_of;
use crate::plugin::protocol::JobDefinition;

/// The value a hash step passes for a runner it can't evaluate as the runner was picked: used
/// once (`github.run_id` and `github.run_attempt`), so the job runs (fails closed).
pub const USED_ONCE_RUNNER: &str =
    "unevaluable runs-on, run ${{ github.run_id }}-${{ github.run_attempt }}";

/// The same value as a GitHub expression, for the end of an `||` chain.
pub const USED_ONCE_RUNNER_EXPRESSION: &str =
    "format('unevaluable runs-on, run {0}-{1}', github.run_id, github.run_attempt)";

/// The reason given for a job whose hash covers a separate runner.
pub const NEEDS_SEPARATE_RUNNER: &str = "it needs a job whose runner only that job can evaluate, which the planner can't know before it runs, so it checks its own pass";

/// The id `cigen hash --runs-on` names `job` by: its config id, or for an instance of a cigen
/// `matrix:` job the name it's generated as, since each instance has its own runner.
pub fn runner_key(job: &JobDefinition) -> &str {
    if job.matrix_entry.is_empty() {
        &job.config_id
    } else {
        &job.id
    }
}

/// `job`, then every job in `jobs` that needs it, directly or through others: the jobs whose
/// hash covers its runner.
pub fn covering<'a>(job: &'a JobDefinition, jobs: &'a [JobDefinition]) -> Vec<&'a JobDefinition> {
    let mut covering = vec![job];
    let mut index = 0;
    while index < covering.len() {
        let current = covering[index];
        for other in jobs {
            let needs_it = other
                .needs
                .iter()
                .any(|need| *need == current.id || *need == current.config_id);
            if needs_it && !covering.iter().any(|seen| seen.id == other.id) {
                covering.push(other);
            }
        }
        index += 1;
    }
    covering
}

/// What every hash step passes for `job`'s runner, if every job can evaluate it alike.
pub fn shared_runner_value(job: &JobDefinition, jobs: &[JobDefinition]) -> Option<String> {
    if let Some(stated) = runs_on_value(job) {
        return stated.ok();
    }
    let (shared, _) = expression_runner_values(job)?;
    let environment = runner_reads_vars(job)
        && covering(job, jobs)
            .iter()
            .any(|job| job.extra.contains_key("environment"));
    shared.ok().filter(|_| !environment)
}

/// What `job`'s own hash step passes for its runner when it's an expression no other job can
/// evaluate: evaluated where `needs`, `strategy`, `matrix` and its `environment`'s `vars` are
/// what the runner saw, or [`USED_ONCE_RUNNER`] for one reading anything else. `None` for a
/// literal runner or a shared one.
pub fn separate_runner_value(job: &JobDefinition, jobs: &[JobDefinition]) -> Option<String> {
    let (_, own) = expression_runner_values(job)?;
    if shared_runner_value(job, jobs).is_some() {
        return None;
    }
    Some(own.unwrap_or_else(|_| USED_ONCE_RUNNER.to_string()))
}

/// The jobs in `jobs` with a separate runner, in `jobs`' order: the index of each is the `<n>`
/// of its `cigen_runs_on_<n>` output.
pub fn separate_runners(jobs: &[JobDefinition]) -> Vec<&JobDefinition> {
    jobs.iter()
        .filter(|job| separate_runner_value(job, jobs).is_some())
        .collect()
}

/// The output a separate runner's value travels in.
pub fn runner_output(index: usize) -> String {
    format!("cigen_runs_on_{index}")
}

/// The separate runners `job`'s hash covers through its needs, with their index, but not its
/// own.
pub fn separate_needs<'a>(
    job: &JobDefinition,
    jobs: &'a [JobDefinition],
) -> Vec<(usize, &'a JobDefinition)> {
    let needs = needs_of(job, jobs);
    separate_runners(jobs)
        .into_iter()
        .enumerate()
        .filter(|(_, runner)| runner.id != job.id && needs.iter().any(|need| need.id == runner.id))
        .collect()
}

/// A GitHub expression (without `${{ }}`) for the value of separate runner `runner` (index
/// `index`) as `job`'s direct needs publish it: the first non-empty of their outputs, in the
/// order of their ids. Empty when none set it (a need skipped, cancelled, or never set it).
pub fn forwarded(
    job: &JobDefinition,
    jobs: &[JobDefinition],
    index: usize,
    runner: &JobDefinition,
) -> String {
    let output = runner_output(index);
    let mut carriers: Vec<&str> = jobs
        .iter()
        .filter(|candidate| {
            job.needs
                .iter()
                .any(|need| *need == candidate.id || *need == candidate.config_id)
        })
        .filter(|candidate| {
            candidate.id == runner.id || needs_of(candidate, jobs).iter().any(|n| n.id == runner.id)
        })
        .map(|candidate| candidate.id.as_str())
        .collect();
    carriers.sort_unstable();
    carriers.dedup();
    carriers
        .iter()
        .map(|id| format!("needs.{id}.outputs.{output}"))
        .collect::<Vec<_>>()
        .join(" || ")
}

/// A job in `jobs` with a separate runner that `job`'s hash covers, for [`NEEDS_SEPARATE_RUNNER`]'s
/// text: its id and the runner it names.
pub fn separate_need_text(job: &JobDefinition, jobs: &[JobDefinition]) -> Option<String> {
    let (_, runner) = separate_needs(job, jobs).into_iter().next()?;
    let runs_on = runner
        .extra
        .get("runs-on")
        .cloned()
        .or_else(|| runner.default_runs_on.first().cloned())
        .unwrap_or_else(|| runner.image.clone());
    Some(format!(
        "{NEEDS_SEPARATE_RUNNER}: `{}` runs on `{}`. To plan it, give `{}` a `runner_platform` and a runner that reads only `github`, `vars` or `inputs`",
        runner.id,
        runs_on.trim(),
        runner.id
    ))
}
