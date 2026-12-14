//! Module steps run from a shared script (`cigen::generated::SHARED_STEP_KEY`): a long command
//! every job runs the same, such as the java module's clean-up, which lists one folder per
//! reactor pom, goes into one file under `.github/cigen/steps/`, named by the command's digest,
//! and the step runs it; the job checks the file's SHA-256 first (`crate::shared_files`). The
//! file starts with `set -e`, so it stops at its first failing command, as the inline step did
//! under GitHub's `bash -e`. A job that can't read the shared files
//! ([`crate::scripts::step_scripts`]), or whose command is shorter than the line that runs the
//! file ([`crate::scripts::shared_is_smaller`]: a small reactor's list), runs the command inline,
//! as written. `cigen generate` writes only the scripts a step names.
//!
//! A module may also add a group of steps in two forms (`cigen::generated::FORM_KEY`): inline,
//! and through local actions under `.github/cigen/`. A job that reads the shared files, outside
//! a container (whose image may have no bash for the actions' steps), keeps the second form;
//! every other job keeps the first.
use crate::scripts::{StepScripts, script_header, shared_command, shared_is_smaller, step_scripts};
use cigen::generated::{FORM_KEY, INLINE_FORM, SHARED_STEP_KEY, step_script_path};
use cigen::plugin::protocol::{JobDefinition, Step, step::StepType};

/// The script name a module step asks for, when it's one of the job's module steps.
fn marked(job: &JobDefinition, index: usize, step: &Step) -> Option<String> {
    let Some(StepType::Run(run)) = &step.step_type else {
        return None;
    };
    let value = run.extra.get(SHARED_STEP_KEY)?;
    if !job.module_steps.contains(&(index as u32)) {
        return None;
    }
    Some(serde_yaml::from_str::<String>(value).unwrap_or_else(|_| value.clone()))
}

/// The form a module step belongs to, when it's one of the job's module steps and has one.
fn form(job: &JobDefinition, index: usize, step: &Step) -> Option<String> {
    let extra = match &step.step_type {
        Some(StepType::Run(run)) => &run.extra,
        Some(StepType::Uses(uses)) => &uses.extra,
        _ => return None,
    };
    let value = extra.get(FORM_KEY)?;
    if !job.module_steps.contains(&(index as u32)) {
        return None;
    }
    Some(serde_yaml::from_str::<String>(value).unwrap_or_else(|_| value.clone()))
}

/// `job`'s steps with each module step of the other form left out, and each marked module
/// step's keys taken off, its command replaced by the line that runs its shared script where the
/// job reads the shared files. `in_container`: the job's steps run in a container. A step of the
/// job's own that sets a key keeps it, so rendering refuses it as no GitHub step key.
pub(crate) fn place(job: &JobDefinition, in_container: bool) -> Vec<Step> {
    let shared = step_scripts(job) == StepScripts::Shared;
    let actions = shared && !in_container;
    let mut steps = Vec::new();
    for (index, original) in job.steps.iter().enumerate() {
        let mut step = original.clone();
        if let Some(form) = form(job, index, original) {
            if (form == INLINE_FORM) == actions {
                continue;
            }
            match &mut step.step_type {
                Some(StepType::Run(run)) => run.extra.remove(FORM_KEY),
                Some(StepType::Uses(uses)) => uses.extra.remove(FORM_KEY),
                _ => None,
            };
        }
        if let (Some(name), Some(StepType::Run(run))) =
            (marked(job, index, original), &mut step.step_type)
        {
            run.extra.remove(SHARED_STEP_KEY);
            if shared {
                let path = step_script_path(&name, &run.command);
                let line = shared_command(&path, "");
                if shared_is_smaller(&run.command, &path, &line) {
                    run.command = line;
                }
            }
        }
        steps.push(step);
    }
    steps
}

/// The shared scripts `jobs` run, by path, with their contents.
pub(crate) fn files<'a>(jobs: impl Iterator<Item = &'a JobDefinition>) -> Vec<(String, String)> {
    let mut files = std::collections::BTreeMap::new();
    for job in jobs {
        if step_scripts(job) != StepScripts::Shared {
            continue;
        }
        for (index, step) in job.steps.iter().enumerate() {
            let (Some(name), Some(StepType::Run(run))) =
                (marked(job, index, step), &step.step_type)
            else {
                continue;
            };
            files.insert(
                step_script_path(&name, &run.command),
                file(&name, &run.command),
            );
        }
    }
    files.into_iter().collect()
}

/// The shared script of a `name` step that runs `command`: stops at its first failing command.
fn file(name: &str, command: &str) -> String {
    format!(
        "{}set -e\n{command}",
        script_header(&format!(
            "A `{name}` step of a module, shared by the jobs that run it."
        ))
    )
}
