//! A job's `toolchains` must name toolchains cigen knows (`crate::inputs::families`): a name it
//! doesn't know would add nothing to the job's hash while reading as if it did.
//!
//! A list the job didn't write (from a template or its workflow, #821) reaches jobs nobody
//! checked it against, so each step the job runs is read for a toolchain's commands (`cargo`,
//! `pnpm`, `uv` and the rest) as written: one the list leaves out is refused, naming the step.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::inputs::narrow::{names, scan};
use crate::schema::CigenConfig;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = inherited(config);
    for (name, workflow) in &config.workflows {
        if let Some(listed) = &workflow.toolchains {
            errors.extend(names_known(
                listed,
                &format!("workflow `{name}`"),
                &["workflows", name, "toolchains"],
            ));
        }
    }
    for (id, job) in &config.jobs {
        // A workflow's list is checked once, at the workflow.
        if job
            .toolchains_from
            .as_deref()
            .is_some_and(|from| from.starts_with("workflow "))
        {
            continue;
        }
        let workflow = job.workflow.as_deref().unwrap_or_default();
        errors.extend(names_known(
            &job.toolchains,
            &format!("job `{id}`"),
            &["workflows", workflow, "jobs", id, "toolchains"],
        ));
    }
    errors
}

/// The names in `listed` (`owner`'s `toolchains`, at `at`) cigen doesn't know, or that repeat.
fn names_known(listed: &[String], owner: &str, at: &[&str]) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (index, name) in listed.iter().enumerate() {
        let repeated = listed[..index].contains(name);
        let index = index.to_string();
        let mut path = at.to_vec();
        path.push(&index);
        if repeated {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("{owner} lists the toolchain `{name}` twice"),
                )
                .at(&path)
                .suggest("Remove one of them."),
            );
        }
        if names().contains(&name.as_str()) {
            continue;
        }
        errors.push(
            ConfigError::new(
                ErrorCode::InvalidValue,
                format!("{owner} lists the toolchain `{name}`, which cigen doesn't know"),
            )
            .at(&path)
            .suggest(format!(
                "Use one of {}. For another tool's lockfile, add the file to the job's `inputs`.",
                names().join(", ")
            )),
        );
    }
    errors
}

/// Each job whose `toolchains` came from a template or its workflow, refused for every
/// toolchain one of its steps (or a step of a command it calls) runs that the list leaves out.
fn inherited(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let Some(from) = &job.toolchains_from else {
            continue;
        };
        let workflow = job.workflow.as_deref().unwrap_or_default();
        // A module's own steps are cigen's, and its toolchain is added for it.
        let own = (job.steps.iter().enumerate())
            .filter(|(index, _)| !job.module_steps.contains(index))
            .map(|(index, step)| {
                let written = (job.step_sources.get(index)).map_or(index, |(written, _)| *written);
                (
                    format!("step {written}"),
                    vec!["workflows", workflow, "jobs", id, "steps"],
                    written,
                    step,
                )
            });
        let commands = crate::inputs::commands_used(config, job).unwrap_or_default();
        let called = commands.iter().flat_map(|name| {
            (config.commands[name].steps.iter().enumerate()).map(move |(index, step)| {
                (
                    format!("step {index} of command `{name}`"),
                    vec!["commands", name.as_str(), "steps"],
                    index,
                    step,
                )
            })
        });
        let mut refused = std::collections::BTreeSet::new();
        for (owner, at, index, step) in own.chain(called) {
            let text = serde_yaml::to_string(step).unwrap_or_default();
            for (family, found) in scan(&[(owner.clone(), text)]) {
                if job.toolchains.iter().any(|name| {
                    crate::inputs::families::family(name)
                        .is_some_and(|listed| listed.name == family)
                }) || !refused.insert(family)
                {
                    continue;
                }
                let index = index.to_string();
                let mut path = at.clone();
                path.push(&index);
                errors.push(
                    ConfigError::new(
                        ErrorCode::UnlistedToolchain,
                        format!(
                            "job `{id}` takes `toolchains: [{}]` from {from}, which leaves out {family}, but {found} runs it: a change to {family}'s lockfiles wouldn't rerun the job",
                            job.toolchains.join(", ")
                        ),
                    )
                    .at(&path)
                    .suggest(format!(
                        "Add `{family}` to the list in {from}, or give the job its own `toolchains:` with every toolchain its steps run."
                    )),
                );
            }
        }
    }
    errors
}
