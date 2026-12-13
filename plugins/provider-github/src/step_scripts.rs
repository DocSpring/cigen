//! Module steps run from a shared script (`cigen::generated::SHARED_STEP_KEY`): a long command
//! every job runs the same, such as the java module's clean-up, which lists one folder per
//! reactor pom, goes into one file under `.github/cigen/steps/`, named by the command's digest,
//! and each step checks that file's SHA-256 and runs it ([`crate::scripts::checked_command`]).
//! The file starts with `set -e`, so it stops at its first failing command, as the inline step
//! did under GitHub's `bash -e`. A job that can't read the shared files
//! ([`crate::scripts::step_scripts`]), or whose command is shorter than the check
//! ([`crate::scripts::shared_is_smaller`]: a small reactor's list), runs the command inline, as
//! written. `cigen generate` writes only the scripts a step runs.
use crate::scripts::{
    StepScripts, checked_command, script_header, shared_is_smaller, step_scripts,
};
use cigen::generated::{SHARED_STEP_KEY, step_script_path};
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

/// `job`'s steps with each marked module step's key taken off, and its command replaced by the
/// line that runs its shared script where the job reads the shared files. A step of the job's
/// own that sets the key keeps it, so rendering refuses it as no GitHub step key.
pub(crate) fn place(job: &JobDefinition) -> Vec<Step> {
    let shared = step_scripts(job) == StepScripts::Shared;
    let mut steps = job.steps.clone();
    for (index, step) in steps.iter_mut().enumerate() {
        let Some(name) = marked(job, index, &job.steps[index]) else {
            continue;
        };
        if let Some(StepType::Run(run)) = &mut step.step_type {
            run.extra.remove(SHARED_STEP_KEY);
            if shared {
                let path = step_script_path(&name, &run.command);
                let checked = checked_command("sh", &path, &file(&name, &run.command), "");
                if shared_is_smaller(&run.command, &checked) {
                    run.command = checked;
                }
            }
        }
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
