//! The GitHub planner (`skip: planner`). A `cigen_plan` job hashes every planned job and looks
//! the hashes up before any job starts; a planned job whose plan is `skip` never gets a runner;
//! and a `cigen_gate` job, the workflow's one required check, passes when every job passed or
//! was skipped, and records the passes.
//!
//! The planner and the gate both run on `ubuntu-latest`, so the pass markers are saved and
//! looked up from the same kind of runner. The Actions cache's version hashes the compression
//! method (zstd where the runner has it, gzip where it doesn't), so a marker saved from a
//! container without zstd would never match the planner's lookup.
mod gate;
mod plan_job;

use crate::context::Context;
use anyhow::{Result, bail};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

pub(crate) const PLAN_JOB: &str = "cigen_plan";
pub(crate) const GATE_JOB: &str = "cigen_gate";
/// The output each planned job sets to the hash it computed, which the gate records.
const HASH_OUTPUT: &str = "cigen_hash";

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
    /// The jobs the planner doesn't plan, which always run, with the reason.
    always: BTreeMap<&'a str, &'static str>,
    install_job: Option<&'a str>,
}

impl<'a> Planning<'a> {
    /// The plan for a workflow's jobs, or `None` when it has no job to plan.
    pub(crate) fn new(
        jobs: &'a [JobDefinition],
        install_job: Option<&'a str>,
    ) -> Result<Option<Self>> {
        let mut planned = BTreeMap::new();
        let mut always = BTreeMap::new();
        for job in jobs {
            match unplanned_reason(job, install_job) {
                None => {
                    planned.insert(job.id.as_str(), job);
                }
                Some(reason) => {
                    always.insert(job.id.as_str(), reason);
                }
            }
        }
        if planned.is_empty() {
            return Ok(None);
        }
        if let Some(job) = jobs
            .iter()
            .find(|job| job.id == PLAN_JOB || job.id == GATE_JOB)
        {
            bail!(
                "job '{}' has a name cigen gives the jobs it adds to a workflow with `skip: planner`: rename it",
                job.id
            );
        }
        Ok(Some(Self {
            jobs,
            planned,
            always,
            install_job,
        }))
    }

    pub(crate) fn is_planned(&self, id: &str) -> bool {
        self.planned.contains_key(id)
    }

    /// Every job a job waits for: its own `needs`, then the install job.
    fn needs(&self, job: &'a JobDefinition) -> Vec<&'a str> {
        let mut needs: Vec<&str> = job.needs.iter().map(String::as_str).collect();
        if let Some(install) = self.install_job
            && job.id != install
            && !needs.contains(&install)
        {
            needs.push(install);
        }
        needs
    }

    pub(crate) fn plan_job(&self, context: &Context) -> Result<Mapping> {
        plan_job::render(self, context)
    }

    pub(crate) fn gate_job(&self) -> Mapping {
        gate::render(self)
    }

    /// Makes a rendered job a planned one: it waits for the planner, runs unless the plan is
    /// `skip`, and outputs the hash it computed for the gate to record.
    pub(crate) fn plan(&self, job: &'a JobDefinition, job_map: &mut Mapping) -> Result<()> {
        let mut clauses = vec![
            "!cancelled()".to_string(),
            format!("needs.{PLAN_JOB}.outputs.plan_{} != 'skip'", job.id),
        ];
        // `!cancelled()` turns off GitHub's rule that a job whose need failed is skipped (so a
        // failed planner runs everything): these put it back for the job's own needs.
        for need in self.needs(job) {
            clauses.push(if self.is_planned(need) {
                format!(
                    "(needs.{need}.result == 'success' || needs.{PLAN_JOB}.outputs.plan_{need} == 'skip')"
                )
            } else {
                format!("needs.{need}.result == 'success'")
            });
        }
        if let Some(own) = job_map.remove("if") {
            let own = match own {
                Value::String(expression) => unwrap_expression(&expression).to_string(),
                Value::Bool(value) => value.to_string(),
                other => bail!(
                    "job '{}': `if` must be an expression, found {other:?}",
                    job.id
                ),
            };
            clauses.push(format!("({own})"));
        }
        job_map.insert(
            "if".into(),
            Value::String(format!("${{{{ {} }}}}", clauses.join(" && "))),
        );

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
        if outputs.contains_key(HASH_OUTPUT) {
            bail!(
                "job '{}' has an output named `{HASH_OUTPUT}`, which cigen sets in a workflow with `skip: planner`: rename it",
                job.id
            );
        }
        outputs.insert(
            HASH_OUTPUT.into(),
            "${{ steps.compute_hash.outputs.job_hash }}".into(),
        );
        Ok(())
    }
}

/// The expression inside `${{ }}`, or the text itself when it isn't wrapped.
fn unwrap_expression(expression: &str) -> &str {
    let trimmed = expression.trim();
    trimmed
        .strip_prefix("${{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .map(str::trim)
        .unwrap_or(trimmed)
}

/// Why the planner leaves a job out, or `None` if it plans it.
fn unplanned_reason(job: &JobDefinition, install_job: Option<&str>) -> Option<&'static str> {
    if install_job == Some(job.id.as_str()) {
        Some("it builds the cigen the planner runs")
    } else if job.skip_mode != "planner" {
        Some("`skip: in_job`")
    } else if !job.skip_flow {
        Some("it has no inputs to check")
    } else if job.extra.contains_key("strategy") {
        Some("it runs GitHub's own matrix, so each entry checks its own pass")
    } else if !job.checkout.is_empty() {
        Some("its checkout options differ from the planner's")
    } else {
        None
    }
}
