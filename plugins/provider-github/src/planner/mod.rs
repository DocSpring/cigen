//! The GitHub planner (`skip: planner`). A `cigen_plan` job hashes every planned job and looks
//! the hashes up before any job starts; a planned job whose plan is `skip` never gets a runner;
//! and a `cigen_gate` job, the workflow's one required check, fails when any job failed or was
//! cancelled, and records the passes. With more than one planned workflow, each gate is named
//! `cigen_gate_<workflow>`, so each workflow has its own required check.
//!
//! The planner and the gate both run on the workflow's `planner: { runs_on }` (`ubuntu-latest`
//! by default), so the pass markers are saved and looked up from the same kind of runner. The
//! Actions cache's version hashes the compression method (zstd where the runner has it, gzip
//! where it doesn't), so a marker saved from a container without zstd would never match the
//! planner's lookup.
mod artifact_warnings;
mod behind;
mod condition;
mod force_input;
mod gate;
mod graph;
mod lookup;
mod plan_job;
mod restore;
mod restore_scripts;
mod sparse;

use crate::context::Context;
use anyhow::{Result, bail};
use cigen::planning::{SELF_DECIDED, workflow_planning};
use cigen::plugin::protocol::JobDefinition;
pub(crate) use force_input::declare_force_input;
use graph::{add_need, need_planner};
use serde_yaml::{Mapping, Value};
pub(crate) use sparse::sparse_set;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const PLAN_JOB: &str = "cigen_plan";
const GATE_JOB: &str = "cigen_gate";
/// The output each planned job sets to the hash it computed, which the gate records.
const HASH_OUTPUT: &str = "cigen_hash";
/// The output and step id of a planned job's last step, which runs only if every step before it
/// succeeded. A job with job-level `continue-on-error` that fails reports `success` to the jobs
/// that need it, so the gate records a pass only when this output is `true`.
pub(crate) const PASSED: &str = "cigen_passed";
/// A planned GitHub matrix's output that's `true` when an entry's toolchain or action-ref check
/// failed. Its `cigen_passed` can't say so: the entries' outputs merge, and an empty or missing
/// value never replaces another entry's, whatever order they finish in (probe run 47868417683),
/// so one entry that passed its check makes `cigen_passed` `true`. Nothing writes this output
/// but `true`, so any entry that writes it keeps the unit from being recorded.
pub(crate) const UNCHECKED: &str = "cigen_unchecked";
/// A planned job's output that's `true` when it ran with no plan from the planner (it failed,
/// was cancelled, timed out, didn't run or wrote nothing), for the gate to warn.
const UNPLANNED: &str = "cigen_unplanned";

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
    workflow_planning(jobs, install_job)
        .is_ok_and(|planning| planning.reasons.values().any(Option::is_none))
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
    crate::state_paths::marker_dir(name)
}

/// Job `name`'s pass key ([`cigen::planning::pass_key`]), where `hash` is a GitHub expression.
fn pass_key(name: &str, hash: &str) -> String {
    cigen::planning::pass_key(name, &format!("${{{{ {hash} }}}}"))
}

/// Quotes `value` for a POSIX shell when it holds anything but plain word characters.
pub(crate) fn shell_quote(value: &str) -> String {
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
    install_job: Option<&'a str>,
    gate: String,
    /// The planner's own checkout options: those every planned job sets that change the files.
    checkout: BTreeMap<String, String>,
    /// The deciding needs whose `cigen_behind_<need>` check a rendered job's condition reads
    /// (`behind.rs`).
    checked: RefCell<BTreeSet<String>>,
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
        let planning = workflow_planning(jobs, install_job)?;
        for job in jobs {
            match planning.reasons[job.id.as_str()] {
                None => {
                    planned.insert(job.id.as_str(), job);
                }
                // Its `if` decides itself: left out, with its `if` alone (`guard`), and its
                // needs don't run for it.
                Some(SELF_DECIDED) => {}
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
            install_job,
            gate,
            checkout: planning.checkout,
            checked: RefCell::default(),
        }))
    }

    pub(crate) fn gate_name(&self) -> &str {
        &self.gate
    }

    /// The workflow the plan is for: every job's.
    pub(crate) fn workflow(&self) -> &str {
        self.jobs.first().map_or("", |job| job.workflow.as_str())
    }

    pub(crate) fn plan_job(&self, context: &Context) -> Result<Mapping> {
        let mut job = plan_job::render(self, context)?;
        bash_steps(&mut job);
        Ok(job)
    }

    pub(crate) fn gate_job(&self, context: &Context) -> Result<Mapping> {
        let mut job = gate::render(self, context)?;
        bash_steps(&mut job);
        Ok(job)
    }

    /// Makes a rendered job a planned one: it waits for the planner, runs unless the plan is
    /// `skip`, and outputs the hash it computed for the gate to record, whether it passed, and
    /// whether it ran without a plan.
    pub(crate) fn plan(&self, job: &'a JobDefinition, job_map: &mut Mapping) -> Result<()> {
        let plan = format!("needs.{PLAN_JOB}.outputs.plan_{} != 'skip'", job.id);
        self.set_condition(job, job_map, Some(plan))?;
        need_planner(job_map);

        let outputs = job_map
            .entry("outputs".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        let Value::Mapping(outputs) = outputs else {
            bail!("job '{}': `outputs` must be a mapping", job.id);
        };
        for output in [HASH_OUTPUT, PASSED, UNCHECKED, UNPLANNED] {
            if outputs.contains_key(output) {
                bail!(
                    "job '{}' has an output named `{output}`, which cigen sets in a workflow with `skip: planner`: rename it",
                    job.id
                );
            }
        }
        // A GitHub matrix records one pass for all its entries, under its unit hash.
        let matrix = cigen::planning::runs_github_matrix(job);
        if matrix {
            outputs.insert(
                UNCHECKED.into(),
                Value::String(format!("${{{{ steps.{PASSED}.outputs.{UNCHECKED} }}}}")),
            );
        }
        let hash = if matrix {
            crate::hash_step::UNIT_OUTPUT
        } else {
            "job_hash"
        };
        outputs.insert(
            HASH_OUTPUT.into(),
            Value::String(format!("${{{{ steps.compute_hash.outputs.{hash} }}}}")),
        );
        outputs.insert(
            PASSED.into(),
            Value::String(format!("${{{{ steps.{PASSED}.outputs.{PASSED} }}}}")),
        );
        // The planner writes `run` or `skip` for every planned job, so a job that runs with
        // neither had no plan.
        outputs.insert(
            UNPLANNED.into(),
            Value::String(format!(
                "${{{{ needs.{PLAN_JOB}.outputs.plan_{} == '' && 'true' || '' }}}}",
                job.id
            )),
        );
        Ok(())
    }

    /// Gives a job the planner doesn't plan, but which waits for a planned job, the condition a
    /// planned job gets (without the plan): GitHub's implicit `success()` covers every job a job
    /// depends on, directly or not, so `cigen_plan` failing (or a planned job's plan being
    /// `skip`) would otherwise skip it. A job whose own `if` decides for itself keeps it.
    pub(crate) fn guard(&self, job: &'a JobDefinition, job_map: &mut Mapping) -> Result<()> {
        // A job whose own `if` decides for itself keeps it as written: one left out for that,
        // or a downloader that would be planned for it but always runs (`planned_despite_status`).
        let decides_itself = condition::configured_condition(job)?
            .is_some_and(|own| condition::decides_itself(&own));
        if self.is_planned(&job.id) || decides_itself || !self.follows_a_planned_job(job) {
            return Ok(());
        }
        self.set_condition(job, job_map, None)
    }

    /// Replaces the job's `if` with `!cancelled()`, then `plan`, then a clause for each job it
    /// needs (and, when a need's `if` decides for itself, one that no job behind it failed:
    /// `behind.rs`), then its own `if`. A `success()` in its own `if` becomes those
    /// clauses instead: GitHub's `success()` is false when a need was skipped, including one the
    /// plan skipped.
    fn set_condition(
        &self,
        job: &'a JobDefinition,
        job_map: &mut Mapping,
        plan: Option<String>,
    ) -> Result<()> {
        let own = condition::own_condition(&job.id, job_map.remove("if").as_ref())?;
        if let Some(own) = own.as_deref().filter(|own| condition::decides_itself(own)) {
            // A planned downloader whose `if` decides for itself (`planned_despite_status`): its
            // own `if` says how its needs' results count, and the plan whether it runs. Other
            // jobs that decide for themselves never get here (`guard`).
            let Some(plan) = plan else {
                bail!(
                    "job '{}': cigen would rewrite an `if` that decides for itself",
                    job.id
                );
            };
            let clauses = [format!("({own})"), plan];
            job_map.insert(
                "if".into(),
                Value::String(format!("${{{{ {} }}}}", clauses.join(" && "))),
            );
            return Ok(());
        }
        let mut clauses = vec!["!cancelled()".to_string()];
        clauses.extend(plan);
        // `!cancelled()` turns off GitHub's rule that a job whose need failed is skipped (so a
        // failed planner runs everything): these put it back for the job's own needs.
        let mut passed = Vec::new();
        let mut reads_plan = false;
        for need in self.needs(job) {
            passed.push(if self.is_planned(need) {
                reads_plan = true;
                format!(
                    "(needs.{need}.result == 'success' || needs.{PLAN_JOB}.outputs.plan_{need} == 'skip')"
                )
            } else {
                format!("needs.{need}.result == 'success'")
            });
        }
        // Behind a need whose `if` decides for itself, a check that no job behind it failed
        // (`behind.rs`).
        let deciding = self.deciding_needs(job);
        passed.extend(deciding.iter().map(|need| behind::clause(need)));
        self.checked
            .borrow_mut()
            .extend(deciding.iter().map(|need| need.to_string()));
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
        // GitHub's `needs` context holds only a job's own needs: a clause reading a planned
        // need's plan needs the planner itself, or it reads nothing and the job never runs when
        // that need's plan is `skip` (a job left out that runs `after` a planned one).
        if reads_plan {
            need_planner(job_map);
        }
        for need in deciding {
            add_need(job_map, &behind::check_job(need));
        }
        Ok(())
    }
}
