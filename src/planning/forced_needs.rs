//! A job the planner doesn't plan runs on every commit, and a running job makes every planned job
//! it `needs` run too (`decide::running`), since it may use what they made. A required gate kept
//! from before the conversion (`re-actors/alls-green` over `toJSON(needs)`) needs every job, so
//! nothing ever skips, and nothing said so (#557). `cigen validate` warns, sorting the needs by
//! what `after` would allow (`after_checks::consumption`): one the job takes nothing from can move
//! to `after`; one it reads only through every need's results and outputs (`toJSON(needs)`,
//! `needs.*`) can't, and the job is a gate `cigen_gate` can stand in for. A need it really uses is
//! left alone.
//!
//! CircleCI's plan keeps every job a staying job requires the same way, so a job without a skip
//! flow that `needs` a job with one, and takes nothing from it, keeps it running (#1077).

use super::condition::{configured_condition, runs_only_on_failure_or_cancel};
use super::local::github_workflows;
use super::{install_job, reason_text, workflow_planning};
use crate::orchestrator::after_checks::consumption;
use crate::schema::{CigenConfig, CigenInstall};
use anyhow::Result;
use std::path::Path;

/// The warning's stable code, in `--format json` output.
pub const CODE: &str = "needs_force_runs";

/// A job that always runs and the planned jobs it `needs` but takes nothing from, which it makes
/// run on every commit.
pub struct Forcing {
    pub job: String,
    /// Why the planner doesn't plan it, as `cigen explain` says it
    pub reason: String,
    /// Needs it takes nothing from, which `after` allows
    pub movable: Vec<String>,
    /// Needs it reads only through every need's results and outputs, as a gate does
    pub gated: Vec<String>,
}

/// One warning for each job, in each GitHub workflow under `skip: planner`, that always runs and
/// `needs` planned jobs it takes nothing from but their results.
pub fn warnings(
    config: &CigenConfig,
    config_file: &str,
    project_root: &Path,
) -> Result<Vec<String>> {
    Ok(forcing(config, config_file, project_root)?
        .iter()
        .map(message)
        .collect())
}

/// The jobs that make planned job `job` run on every commit, for `cigen explain`.
pub fn forced_by(
    config: &CigenConfig,
    config_file: &str,
    project_root: &Path,
    job: &str,
) -> Result<Vec<String>> {
    Ok(forcing(config, config_file, project_root)?
        .into_iter()
        .filter(|forcing| {
            forcing
                .movable
                .iter()
                .chain(&forcing.gated)
                .any(|need| need == job)
        })
        .map(|forcing| forcing.job)
        .collect())
}

/// Every [`Forcing`]: in the GitHub workflows under `skip: planner`, in workflow and job order,
/// then on CircleCI, in job order.
pub fn forcing(
    config: &CigenConfig,
    config_file: &str,
    project_root: &Path,
) -> Result<Vec<Forcing>> {
    let mut found = github_forcing(config, config_file, project_root)?;
    found.extend(circleci_forcing(config, project_root)?);
    Ok(found)
}

/// On CircleCI (#1077), the plan keeps every job a staying job requires, so a job without a skip
/// flow keeps each job with one that it `needs` and takes nothing from. A need it restores the
/// outputs of may skip already, and an approval decides nothing about its needs' work. A job with
/// its own `restore_cache` or `attach_workspace` step, or one in a project command it calls, gets
/// no warning (#1097): cigen can't tell
/// what the step reads, and `after` would leave the job on what an earlier pipeline saved.
fn circleci_forcing(config: &CigenConfig, project_root: &Path) -> Result<Vec<Forcing>> {
    if !config
        .providers
        .iter()
        .any(|provider| provider == "circleci")
    {
        return Ok(Vec::new());
    }
    let mut instances = config.clone();
    crate::orchestrator::expand_instances(&mut instances)?;
    // The steps as written, before modules add their own caches.
    let own_restore = |id: &str| {
        (instances.jobs.get(id)).is_none_or(|job| {
            crate::orchestrator::after_checks::restores_own(&instances, job, "circleci")
        })
    };
    let mut expanded = instances.clone();
    crate::modules::expand_jobs(&mut expanded, "circleci", project_root)?;
    let flows = crate::skip_flow::SkipFlows::new(&expanded);
    let skips = |id: &str| flows.of(id, "circleci").is_ok();
    let mut found = Vec::new();
    for (id, job) in &expanded.jobs {
        let Err(reason) = flows.of(id, "circleci") else {
            continue;
        };
        if crate::skip_flow::is_approval(job) || own_restore(id) {
            continue;
        }
        let restored = crate::orchestrator::after_checks::restored_needs(&expanded, "circleci", id);
        let movable: Vec<String> = (job.needs.iter())
            .filter(|need| skips(need) && !job.after.contains(need) && !restored.contains(need))
            .filter(|need| consumption(&expanded, "circleci", id, need, true).is_empty())
            .cloned()
            .collect();
        if !movable.is_empty() {
            found.push(Forcing {
                job: id.clone(),
                reason: reason.to_string(),
                movable,
                gated: Vec::new(),
            });
        }
    }
    Ok(found)
}

/// Every [`Forcing`] in the GitHub workflows under `skip: planner`, in workflow and job order.
fn github_forcing(
    config: &CigenConfig,
    config_file: &str,
    project_root: &Path,
) -> Result<Vec<Forcing>> {
    if !config.providers.iter().any(|provider| provider == "github") {
        return Ok(Vec::new());
    }
    let install = match &config.cigen_install {
        CigenInstall::Job(id) => Some(id.as_str()),
        CigenInstall::Release => None,
    };
    // Expanded as generation expands it, as `after_checks` reads it.
    let mut expanded = config.clone();
    crate::orchestrator::expand_instances(&mut expanded)?;
    crate::modules::expand_jobs(&mut expanded, "github", project_root)?;
    let mut found = Vec::new();
    for jobs in github_workflows(config, config_file, project_root)?.values() {
        if !jobs.iter().any(|job| job.skip_mode == "planner") {
            continue;
        }
        let install = install_job(jobs, install)?;
        let planning = workflow_planning(jobs, install)?;
        let planned = |id: &str| planning.reasons.get(id).is_some_and(Option::is_none);
        for job in jobs {
            let Some(Some(reason)) = planning.reasons.get(job.id.as_str()) else {
                continue;
            };
            // One that runs only when something failed makes nothing run on a green run.
            let failure_only = configured_condition(job)
                .ok()
                .flatten()
                .is_some_and(|own| runs_only_on_failure_or_cancel(&own));
            if failure_only {
                continue;
            }
            let consumes = |need: &str, every: bool| {
                !consumption(&expanded, "github", &job.id, need, every).is_empty()
            };
            let (mut movable, mut gated) = (Vec::new(), Vec::new());
            let forced = (job.needs.iter())
                .filter(|need| planned(need))
                .filter(|need| !job.after.contains(need) && !job.restores.contains(need));
            for need in forced {
                if !consumes(need, true) {
                    movable.push(need.clone());
                } else if !consumes(need, false) {
                    gated.push(need.clone());
                }
            }
            if !movable.is_empty() || !gated.is_empty() {
                found.push(Forcing {
                    job: job.id.clone(),
                    reason: reason_text(reason, job, jobs, install),
                    movable,
                    gated,
                });
            }
        }
    }
    Ok(found)
}

fn message(forcing: &Forcing) -> String {
    let Forcing {
        job,
        reason,
        movable,
        gated,
    } = forcing;
    let forced: Vec<String> = movable.iter().chain(gated).cloned().collect();
    let they = if forced.len() == 1 {
        "it runs on every commit too and never skips"
    } else {
        "they run on every commit too and never skip"
    };
    let mut text = format!(
        "job `{job}` runs on every commit ({reason}) and `needs` {}, so {they}: the planner runs \
         every job a running job needs.",
        and_list(&forced)
    );
    let pronoun = |list: &[String]| if list.len() == 1 { "it" } else { "them" };
    if !movable.is_empty() {
        text.push_str(&format!(
            " `{job}` takes nothing cigen knows of from {list}. If it takes nothing, list {it} in its \
             `after` instead of `needs`, and `{job}` still waits for {it} while the planner may skip \
             {it}. If it takes files {list} {make}, declare them in the `artifacts` of {list}, and \
             cigen hands them on when {it} {skip}.",
            list = and_list(movable),
            it = pronoun(movable),
            make = if movable.len() == 1 { "makes" } else { "make" },
            skip = if movable.len() == 1 { "skips" } else { "skip" },
        ));
    }
    if !gated.is_empty() {
        text.push_str(&format!(
            " `{job}` reads every need's results and outputs (`toJSON(needs)`, `needs.*`), so `after` \
             can't hold {}: if it only checks that they passed, as a required gate with \
             `re-actors/alls-green` does, drop `{job}` and make `cigen_gate` the required check, which \
             fails when a job failed or didn't run when it should have.",
            and_list(gated)
        ));
    }
    text
}

/// `a`, `a` and `b`, or `a`, `b` and `c`, each in backticks.
pub fn and_list(names: &[String]) -> String {
    let named: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
    match named.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}
