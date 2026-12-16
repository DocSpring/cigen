//! The job's steps in the order they run, each command's steps read where the job calls it.
//!
//! What a step leaves behind (a write cigen can't name, a file that sets the environment, git
//! hooks) refuses only the steps after it, so a command's steps are read at the call, from the
//! job's own steps or another command's, or inside a `when:` or `unless:` there (#855): a command
//! used last in the job is read last (#595). A command the steps name elsewhere (in a parameter's
//! value) is read after every step, once more before them too, so what it leaves behind reaches
//! every step either way: over-refusing is the safe side.

use super::{Starts, Walk, parameters};
use crate::inputs::trust::{Owner, called_command, step_origin};
use crate::schema::{CigenConfig, Job};
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeSet;

impl Walk<'_> {
    /// Every step of `job` (but those its modules added) and of the `commands` it uses, in the
    /// order they run, then the commands' parameters' defaults.
    pub(super) fn steps_in_order(
        &mut self,
        config: &CigenConfig,
        job: &Job,
        commands: &BTreeSet<String>,
        starts: &Starts,
        environments: &[Vec<super::job_env::Group>],
    ) -> Result<()> {
        // Every step that may call a command, for the values its parameters may take.
        let mut calls = vec![serde_json::to_value(&job.steps)?];
        for name in commands {
            calls.push(serde_json::to_value(&config.commands[name].steps)?);
        }
        self.compose_env(environments, &calls);
        let called = called_in_order(config, job, commands);
        let elsewhere: Vec<&String> = commands
            .iter()
            .filter(|name| !called.contains(*name))
            .collect();
        // Read first, too: what they leave behind may reach every step.
        for name in &elsewhere {
            self.command_steps(config, name, &calls, starts)?;
        }
        // Steps a module added are left out: their text is cigen's own, each module checks the
        // parameters it puts into them as plain values, and the module's entry and inputs hash
        // them. Each step runs in a shell of its own, so moves don't carry over.
        let job_at = self.policy.job_at.clone();
        for (index, step) in job.steps.iter().enumerate() {
            if job.module_steps.contains(&index) {
                // A module's step may restore a cache into the project (#602).
                self.note_opaque();
                self.later_opaque_step();
                continue;
            }
            let value = serde_json::to_value(step)?;
            let as_written = self.written_steps.get(index).unwrap_or(&value).clone();
            let index = (job.step_sources.get(index)).map_or(index, |(written, _)| *written);
            let origin = step_origin(&Owner::Job(&job_at), index, &as_written);
            self.step(config, &value, origin, &calls, starts)?;
        }
        for name in &elsewhere {
            self.command_steps(config, name, &calls, starts)?;
        }
        // A parameter's default fills `<< parameters.x >>` when a call leaves it out, so it's
        // read like any other step string (a call's own values are in its step). It's never a
        // step of its own, so a `trust_inputs` in it counts for nothing.
        self.depth += 1;
        for name in commands {
            for (parameter, declared) in &config.commands[name].parameters {
                let Some(default) = &declared.default else {
                    continue;
                };
                let at = ["commands", name, "parameters", parameter, "default"]
                    .map(String::from)
                    .to_vec();
                let origin = crate::inputs::trust::Origin {
                    at,
                    label: format!("the default of parameter `{parameter}` of command `{name}`"),
                    fix: crate::inputs::trust::Fix::Nothing,
                    trusted: None,
                };
                let default = serde_json::to_value(default)?;
                self.as_origin(origin, |walk| walk.value(&default, starts))?;
            }
        }
        self.depth -= 1;
        Ok(())
    }

    /// The step `step`: read as data and, when it calls a command, followed by the command's
    /// steps, read where it runs.
    fn step(
        &mut self,
        config: &CigenConfig,
        step: &Value,
        origin: crate::inputs::trust::Origin,
        calls: &[Value],
        starts: &Starts,
    ) -> Result<()> {
        if crate::inputs::trust::branch(step).is_some() {
            return self.branch(config, step, &origin, calls, starts);
        }
        self.read_step(step, origin, starts)?;
        match called_command(config, step) {
            Some(name) if !self.reading.iter().any(|reading| reading == name) => {
                self.command_steps(config, name, calls, starts)
            }
            _ => Ok(()),
        }
    }

    /// One step, read as data, with what it means after an image pulled by a reference cigen
    /// can't see (`docker::later_use`, #806) and for a command input's variable in later steps
    /// (`docker::command_values`).
    fn read_step(
        &mut self,
        step: &Value,
        origin: crate::inputs::trust::Origin,
        starts: &Starts,
    ) -> Result<()> {
        self.step_text = step.to_string();
        // In the step's origin, so its `trust_inputs` covers a later use there too (#857).
        self.as_origin(origin, |walk| {
            walk.later_step(step);
            walk.value(step, starts)
        })?;
        self.env_file_mentioned |= crate::inputs::paths::mentions_env_file(&self.step_text);
        self.note_left_running(step);
        Ok(())
    }

    /// A CircleCI `when:` or `unless:` step (#768): its condition read as the step's, and each
    /// step inside read as one of its own, so a `trust_inputs` beside a `run:` there covers that
    /// step alone. A command called inside is read there, where it runs (#855).
    fn branch(
        &mut self,
        config: &CigenConfig,
        step: &Value,
        origin: &crate::inputs::trust::Origin,
        calls: &[Value],
        starts: &Starts,
    ) -> Result<()> {
        let Some((name, steps)) = crate::inputs::trust::branch(step) else {
            return self.read_step(step, origin.clone(), starts);
        };
        let mut rest = step.clone();
        if let Some(body) = rest.get_mut(name).and_then(Value::as_object_mut) {
            body.remove("steps");
        }
        self.as_origin(origin.clone(), |walk| walk.value(&rest, starts))?;
        // A step inside may not run: a build there doesn't count (`docker::runs`).
        self.conditional += 1;
        let mut read = Ok(());
        for (index, inner) in steps.iter().enumerate() {
            let inner_origin = crate::inputs::trust::branch_origin(origin, name, index, inner);
            read = self.step(config, inner, inner_origin, calls, starts);
            if read.is_err() {
                break;
            }
        }
        self.conditional -= 1;
        read
    }

    /// The steps of the command `name`, with the values its parameters may take.
    fn command_steps(
        &mut self,
        config: &CigenConfig,
        name: &str,
        calls: &[Value],
        starts: &Starts,
    ) -> Result<()> {
        let command = &config.commands[name];
        let values = parameters::values(name, command, calls);
        let outer = std::mem::replace(&mut self.parameters, values);
        self.reading.push(name.to_string());
        let mut read = Ok(());
        for (index, step) in command.steps.iter().enumerate() {
            let value = serde_json::to_value(step)?;
            let origin = step_origin(&Owner::Command(name), index, &value);
            read = self.step(config, &value, origin, calls, starts);
            if read.is_err() {
                break;
            }
        }
        self.reading.pop();
        self.parameters = outer;
        read
    }
}

/// The commands the job's steps call as steps, directly, inside a `when:` or `unless:`, or through
/// the commands they call.
fn called_in_order(
    config: &CigenConfig,
    job: &Job,
    commands: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut called = BTreeSet::new();
    let mut pending: Vec<Value> = (job.steps.iter())
        .filter_map(|step| serde_json::to_value(step).ok())
        .collect();
    while let Some(step) = pending.pop() {
        if let Some((_, inner)) = crate::inputs::trust::branch(&step) {
            pending.extend(inner.iter().cloned());
            continue;
        }
        if let Some(name) = called_command(config, &step)
            && commands.contains(name)
            && called.insert(name.to_string())
        {
            pending.extend(
                (config.commands[name].steps.iter())
                    .filter_map(|step| serde_json::to_value(step).ok()),
            );
        }
    }
    called
}
