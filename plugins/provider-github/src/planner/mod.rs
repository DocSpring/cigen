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
mod jobs;
mod lookup;
pub(crate) mod outputs_action;
mod plan_job;
mod plan_outputs;
mod queue;
mod restore;
pub(crate) mod restore_scripts;
mod sparse;

use crate::context::Context;
use anyhow::{Result, bail};
use cigen::planning::{SELF_DECIDED, workflow_planning};
use cigen::plugin::protocol::JobDefinition;
pub(crate) use force_input::declare_force_input;
use graph::{add_need, need_planner};
pub(crate) use queue::triggers_merge_group;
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

/// Quotes `value` for a POSIX shell when it holds anything but plain word characters: in single
/// quotes, or, when it holds a `` ` `` or `$` (a reason that names a key, `` `skip: in_job` ``), in
/// double quotes with those escaped. ShellCheck reads either inside single quotes as an expansion
/// that won't happen (SC2016, #584), though the text is meant literally.
pub(crate) fn shell_quote(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '='));
    if plain {
        value.to_string()
    } else if value.contains(['`', '$']) {
        let mut quoted = String::from("\"");
        for c in value.chars() {
            if matches!(c, '\\' | '"' | '$' | '`') {
                quoted.push('\\');
            }
            quoted.push(c);
        }
        quoted.push('"');
        quoted
    } else {
        format!("'{}'", value.replace('\'', r"'\''"))
    }
}

/// One workflow's plan: which of its jobs the planner plans, and why it leaves out the others.
pub(crate) struct Planning<'a> {
    jobs: &'a [JobDefinition],
    planned: BTreeMap<&'a str, &'a JobDefinition>,
    /// Each planned job's key: its place in `planned`. The plan job writes a job's outputs under
    /// it (`hash_<key>`, `plan_<key>`; [`Planning::output`]), since a split matrix's job ids run
    /// to 70 characters and the workflow names each output several times a job.
    keys: BTreeMap<&'a str, usize>,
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
        let keys = planned
            .keys()
            .enumerate()
            .map(|(key, name)| (*name, key))
            .collect();
        Ok(Some(Self {
            jobs,
            planned,
            keys,
            always,
            install_job,
            gate,
            checkout: planning.checkout,
            checked: RefCell::default(),
        }))
    }

    /// Planned job `job`'s key ([`Planning::keys`]), or `None` for a job the planner doesn't plan.
    pub(crate) fn key(&self, job: &str) -> Option<usize> {
        self.keys.get(job).copied()
    }

    /// The name of job `job`'s `prefix` output of the plan job (`hash`, `plan`, `matched`...):
    /// `<prefix>_<key>`. A job the planner doesn't plan has no outputs, and its id finds none:
    /// GitHub job ids start with a letter or `_`, so one is never a key.
    pub(crate) fn output(&self, prefix: &str, job: &str) -> String {
        match self.key(job) {
            Some(key) => format!("{prefix}_{key}"),
            None => format!("{prefix}_{job}"),
        }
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
}

#[cfg(test)]
mod quote_tests {
    use super::shell_quote;

    /// Each value reaches the command as written, whichever quotes it takes.
    #[test]
    fn a_quoted_value_reaches_the_shell_as_written() {
        for value in [
            "plain",
            "it has no inputs to check",
            "lint=`skip: in_job`",
            "a $HOME and ${x} and $(id) and `id`",
            "quotes ' and \" and \\ too",
            "",
        ] {
            let quoted = shell_quote(value);
            let output = std::process::Command::new("sh")
                .args(["-c", &format!("printf %s {quoted}")])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(output.stdout).unwrap(), value, "{quoted}");
        }
    }

    #[test]
    fn a_backtick_takes_double_quotes() {
        assert_eq!(shell_quote("a=`b`"), "\"a=\\`b\\`\"");
        assert_eq!(shell_quote("a b"), "'a b'");
    }
}
