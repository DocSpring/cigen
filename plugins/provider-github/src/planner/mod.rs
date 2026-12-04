//! The GitHub planner (`skip: planner`). A `cigen_plan` job hashes every planned job and looks
//! the hashes up before any job starts; a planned job whose plan is `skip` never gets a runner;
//! and a `cigen_gate` job, the workflow's one required check, fails when any job failed or was
//! cancelled, and records the passes. With more than one planned workflow, each gate is named
//! `cigen_gate_<workflow>`, so each workflow has its own required check.
//!
//! The planner and the gate both run on `ubuntu-latest`, so the pass markers are saved and
//! looked up from the same kind of runner. The Actions cache's version hashes the compression
//! method (zstd where the runner has it, gzip where it doesn't), so a marker saved from a
//! container without zstd would never match the planner's lookup.
mod condition;
mod gate;
mod plan_job;

use crate::context::Context;
use crate::job::cigen_from;
use crate::runner::runner_oses;
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use cigen::schema::RunnerOs;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const PLAN_JOB: &str = "cigen_plan";
const GATE_JOB: &str = "cigen_gate";
/// The output each planned job sets to the hash it computed, which the gate records.
const HASH_OUTPUT: &str = "cigen_hash";
/// The output and step id of a planned job's last step, which runs only if every step before it
/// succeeded. A job with job-level `continue-on-error` that fails reports `success` to the jobs
/// that need it, so the gate records a pass only when this output is `true`.
pub(crate) const PASSED: &str = "cigen_passed";

/// The gate's job id: `cigen_gate`, or `cigen_gate_<workflow>` when `several_planned`, so two
/// workflows' gates never report check runs of the same name.
pub(crate) fn gate_job_name(workflow: &str, several_planned: bool) -> String {
    if several_planned {
        format!("{GATE_JOB}_{workflow}")
    } else {
        GATE_JOB.to_string()
    }
}

/// Whether the planner plans any of `jobs`, so their workflow gets a planner and a gate.
pub(crate) fn plans_any(jobs: &[JobDefinition], install_job: Option<&str>) -> bool {
    jobs.iter()
        .any(|job| matches!(unplanned_reason(job, install_job), Ok(None)))
}

/// Gives every run step of the planner or the gate `shell: bash`, which its scripts are written
/// for: a workflow's `defaults.run.shell` (`sh`, `pwsh`) would otherwise apply to them.
fn bash_steps(job: &mut Mapping) {
    let Some(serde_yaml::Value::Sequence(steps)) = job.get_mut("steps") else {
        return;
    };
    for step in steps
        .iter_mut()
        .filter_map(serde_yaml::Value::as_mapping_mut)
    {
        if step.contains_key("run") {
            step.insert("shell".into(), "bash".into());
        }
    }
}

/// Where job `name`'s pass marker goes before the cache saves it.
fn marker_path(name: &str) -> String {
    format!(".cigen/skip-cache/{name}")
}

/// Job `name`'s pass key, `cigen/<scheme>/<generation>/<job>/<hash>`, where `hash` is a GitHub
/// expression. The hash covers the job's runner, so the key needs no OS part.
fn pass_key(name: &str, hash: &str) -> String {
    format!("cigen/1/0/{name}/${{{{ {hash} }}}}")
}

/// Quotes `value` for a POSIX shell when it holds anything but plain word characters.
fn shell_quote(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '='));
    if plain {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', r"'\''"))
    }
}

/// One workflow's plan: which of its jobs the planner plans, and why it leaves out the others.
pub(crate) struct Planning<'a> {
    jobs: &'a [JobDefinition],
    planned: BTreeMap<&'a str, &'a JobDefinition>,
    /// The jobs the planner doesn't plan, which always run, with the reason. Every job one of
    /// them needs runs too.
    always: BTreeMap<&'a str, &'static str>,
    /// Jobs whose own `if` calls `failure()`, `always()` or `cancelled()`: the planner doesn't plan them, leaves their
    /// `if` alone, and doesn't run their needs for them.
    self_decided: BTreeSet<&'a str>,
    install_job: Option<&'a str>,
    gate: String,
}

impl<'a> Planning<'a> {
    /// The plan for a workflow's jobs, or `None` when it has no job to plan.
    pub(crate) fn new(
        jobs: &'a [JobDefinition],
        install_job: Option<&'a str>,
        gate: String,
    ) -> Result<Option<Self>> {
        let mut planned = BTreeMap::new();
        let mut always = BTreeMap::new();
        let mut self_decided = BTreeSet::new();
        for job in jobs {
            match unplanned_reason(job, install_job)? {
                None => {
                    planned.insert(job.id.as_str(), job);
                }
                Some(SELF_DECIDED) => {
                    self_decided.insert(job.id.as_str());
                }
                Some(reason) => {
                    always.insert(job.id.as_str(), reason);
                }
            }
        }
        if planned.is_empty() {
            return Ok(None);
        }
        if let Some(job) = jobs.iter().find(|job| job.id == PLAN_JOB || job.id == gate) {
            bail!(
                "job '{}' has a name cigen gives the jobs it adds to a workflow with `skip: planner`: rename it",
                job.id
            );
        }
        Ok(Some(Self {
            jobs,
            planned,
            always,
            self_decided,
            install_job,
            gate,
        }))
    }

    pub(crate) fn gate_name(&self) -> &str {
        &self.gate
    }

    /// Whether `job` waits, directly or through other jobs, for a planned job.
    fn follows_a_planned_job(&self, job: &JobDefinition) -> bool {
        let by_id: BTreeMap<&str, &JobDefinition> =
            self.jobs.iter().map(|job| (job.id.as_str(), job)).collect();
        let mut seen = BTreeSet::new();
        let mut queue = self.needs(job);
        while let Some(need) = queue.pop() {
            if self.is_planned(need) {
                return true;
            }
            if seen.insert(need)
                && let Some(need) = by_id.get(need)
            {
                queue.extend(self.needs(need));
            }
        }
        false
    }

    pub(crate) fn is_planned(&self, id: &str) -> bool {
        self.planned.contains_key(id)
    }

    /// Every job a job waits for: its own `needs`, then the install job if it takes cigen from
    /// it (`cigen_from`).
    fn needs(&self, job: &'a JobDefinition) -> Vec<&'a str> {
        let mut needs: Vec<&str> = job.needs.iter().map(String::as_str).collect();
        if let Some(install) = cigen_from(job, self.jobs, self.install_job)
            && !needs.contains(&install)
        {
            needs.push(install);
        }
        needs
    }

    pub(crate) fn plan_job(&self, context: &Context) -> Result<Mapping> {
        let mut job = plan_job::render(self, context)?;
        bash_steps(&mut job);
        Ok(job)
    }

    pub(crate) fn gate_job(&self) -> Mapping {
        let mut job = gate::render(self);
        bash_steps(&mut job);
        job
    }

    /// Makes a rendered job a planned one: it waits for the planner, runs unless the plan is
    /// `skip`, and outputs the hash it computed for the gate to record, and whether it passed.
    pub(crate) fn plan(&self, job: &'a JobDefinition, job_map: &mut Mapping) -> Result<()> {
        let plan = format!("needs.{PLAN_JOB}.outputs.plan_{} != 'skip'", job.id);
        self.set_condition(job, job_map, Some(plan))?;

        match job_map.get_mut("needs") {
            Some(Value::Sequence(needs)) => needs.push(PLAN_JOB.into()),
            _ => {
                job_map.insert("needs".into(), Value::Sequence(vec![PLAN_JOB.into()]));
            }
        }

        let outputs = job_map
            .entry("outputs".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        let Value::Mapping(outputs) = outputs else {
            bail!("job '{}': `outputs` must be a mapping", job.id);
        };
        for output in [HASH_OUTPUT, PASSED] {
            if outputs.contains_key(output) {
                bail!(
                    "job '{}' has an output named `{output}`, which cigen sets in a workflow with `skip: planner`: rename it",
                    job.id
                );
            }
        }
        outputs.insert(
            HASH_OUTPUT.into(),
            "${{ steps.compute_hash.outputs.job_hash }}".into(),
        );
        outputs.insert(
            PASSED.into(),
            Value::String(format!("${{{{ steps.{PASSED}.outputs.{PASSED} }}}}")),
        );
        Ok(())
    }

    /// Gives a job the planner doesn't plan, but which waits for a planned job, the condition a
    /// planned job gets (without the plan): GitHub's implicit `success()` covers every job a job
    /// depends on, directly or not, so `cigen_plan` failing (or a planned job's plan being
    /// `skip`) would otherwise skip it. A job whose own `if` decides for itself keeps it.
    pub(crate) fn guard(&self, job: &'a JobDefinition, job_map: &mut Mapping) -> Result<()> {
        if self.is_planned(&job.id)
            || self.self_decided.contains(job.id.as_str())
            || !self.follows_a_planned_job(job)
        {
            return Ok(());
        }
        self.set_condition(job, job_map, None)
    }

    /// Replaces the job's `if` with `!cancelled()`, then `plan`, then a clause for each job it
    /// needs, then its own `if`. A `success()` in its own `if` becomes those clauses instead:
    /// GitHub's `success()` is false when a need was skipped, including one the plan skipped.
    fn set_condition(
        &self,
        job: &'a JobDefinition,
        job_map: &mut Mapping,
        plan: Option<String>,
    ) -> Result<()> {
        let own = condition::own_condition(&job.id, job_map.remove("if").as_ref())?;
        // Jobs that decide for themselves are left alone (`unplanned_reason`, `guard`).
        debug_assert!(!own.as_deref().is_some_and(condition::decides_itself));
        let mut clauses = vec!["!cancelled()".to_string()];
        clauses.extend(plan);
        // `!cancelled()` turns off GitHub's rule that a job whose need failed is skipped (so a
        // failed planner runs everything): these put it back for the job's own needs.
        let mut passed = Vec::new();
        for need in self.needs(job) {
            passed.push(if self.is_planned(need) {
                format!(
                    "(needs.{need}.result == 'success' || needs.{PLAN_JOB}.outputs.plan_{need} == 'skip')"
                )
            } else {
                format!("needs.{need}.result == 'success'")
            });
        }
        let passed = if passed.is_empty() {
            "true".to_string()
        } else {
            passed.join(" && ")
        };
        match own {
            Some(own) => match condition::replace_success(&own, &passed) {
                Some(own) => clauses.push(format!("({own})")),
                None => {
                    clauses.push(passed);
                    clauses.push(format!("({own})"));
                }
            },
            None => clauses.push(passed),
        }
        clauses.retain(|clause| clause != "true");
        job_map.insert(
            "if".into(),
            Value::String(format!("${{{{ {} }}}}", clauses.join(" && "))),
        );
        Ok(())
    }
}

/// The reason given for a job whose own `if` calls `failure()`, `always()` or `cancelled()`.
const SELF_DECIDED: &str =
    "its `if` calls `failure()`, `always()` or `cancelled()`, so it decides itself when it runs";

/// The reason given for a job on a Windows runner, which checks its own pass.
pub(crate) const WINDOWS_REASON: &str =
    "it runs on Windows, where text files check out with CRLF, so it checks its own pass";

/// Why the planner leaves a job out because of its runner, if it does. The planner, on Linux,
/// would hash LF text where a Windows job checks out CRLF (`core.autocrlf`), so it would never
/// find the job's pass; a runner cigen can't resolve might be Windows.
fn os_reason(job: &JobDefinition) -> Option<&'static str> {
    let oses = runner_oses(job);
    if oses.contains(&Some(RunnerOs::Windows)) {
        Some(WINDOWS_REASON)
    } else if oses.contains(&None) {
        Some(
            "its runner is an expression cigen can't resolve, and on Windows its text would check out with CRLF, so it checks its own pass",
        )
    } else {
        None
    }
}

/// Why the planner leaves a job out, or `None` if it plans it.
fn unplanned_reason(
    job: &JobDefinition,
    install_job: Option<&str>,
) -> Result<Option<&'static str>> {
    let own = condition::configured_condition(job)?;
    Ok(if install_job == Some(job.id.as_str()) {
        Some("it builds the cigen the planner runs")
    } else if own.as_deref().is_some_and(condition::decides_itself) {
        // Before the other reasons: such a job mustn't run its needs for them, as a job the
        // planner always runs would (a notify job with `if: failure()` would run every job).
        Some(SELF_DECIDED)
    } else if job.skip_mode != "planner" {
        Some("`skip: in_job`")
    } else if !job.skip_flow {
        Some("it has no inputs to check")
    } else if job.extra.contains_key("strategy") {
        Some("it runs GitHub's own matrix, so each entry checks its own pass")
    } else if let Some(reason) = os_reason(job) {
        Some(reason)
    } else if !job.checkout.is_empty() {
        Some("its checkout options differ from the planner's")
    } else {
        None
    })
}
