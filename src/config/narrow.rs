//! A job's `toolchains` must name toolchains cigen knows (`crate::inputs::families`): a name it
//! doesn't know would add nothing to the job's hash while reading as if it did.
//!
//! A list the job didn't write (from a template or its workflow, #821) reaches jobs nobody
//! checked it against, so each step the job runs is read for a toolchain's commands (`cargo`,
//! `pnpm`, `uv` and the rest) as written: one the list leaves out is refused, naming the step.
//!
//! `toolchains: none` is read the same way, wherever it came from: a step (or a module) that
//! runs a toolchain is refused unless the job's `inputs` list that toolchain's pin, which is the
//! honest form of "the pin, not the lockfile".

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::inputs::narrow::{names, scan};
use crate::schema::CigenConfig;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = inherited(config);
    errors.extend(none_used(config));
    for (name, workflow) in &config.workflows {
        if let Some(listed) = (workflow.toolchains.as_ref())
            .filter(|listed| listed.as_slice() != [crate::schema::NO_TOOLCHAINS])
        {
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
        if job.no_toolchains() {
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
        if job.no_toolchains() {
            continue;
        }
        let texts = match step_texts(config, id, job) {
            Ok(texts) => texts,
            Err(error) => {
                errors.push(unreadable(id, job, &error));
                continue;
            }
        };
        let mut refused = std::collections::BTreeSet::new();
        for (owner, at, index, text) in texts {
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

/// Each step the job runs that isn't a module's, and each step of a command it calls: where
/// A step's YAML, with who wrote it (`step 2`), its path's head and its index there.
type StepText<'a> = (String, Vec<&'a str>, usize, String);

/// it's written, its path's head and index, and the step.
fn step_texts<'a>(
    config: &'a CigenConfig,
    id: &'a str,
    job: &'a crate::schema::Job,
) -> anyhow::Result<Vec<StepText<'a>>> {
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
    let commands = crate::inputs::commands_used(config, job)?;
    let called = (commands.iter())
        .filter_map(|name| config.commands.get_key_value(name))
        .flat_map(|(name, command)| {
            (command.steps.iter().enumerate()).map(move |(index, step)| {
                (
                    format!("step {index} of command `{name}`"),
                    vec!["commands", name.as_str(), "steps"],
                    index,
                    step,
                )
            })
        });
    (own.chain(called))
        .map(|(owner, at, index, step)| Ok((owner, at, index, serde_yaml::to_string(step)?)))
        .collect()
}

/// A job whose steps couldn't be read for the toolchains they run: refused rather than
/// trusted, since its list (or `none`) can't be checked.
fn unreadable(id: &str, job: &crate::schema::Job, error: &anyhow::Error) -> ConfigError {
    let workflow = job.workflow.as_deref().unwrap_or_default();
    ConfigError::new(
        ErrorCode::UnlistedToolchain,
        format!(
            "job `{id}`'s steps couldn't be read for the toolchains they run ({error:#}), so its `toolchains` can't be checked"
        ),
    )
    .at(&["workflows", workflow, "jobs", id, "toolchains"])
    .suggest("Remove the job's `toolchains` (it then hashes every toolchain's lockfiles), or report this as a cigen bug.")
}

/// Each job with `toolchains: none` whose steps (or a command's), or a module, run a toolchain
/// whose pin the job's `inputs` don't list: `none` would drop that toolchain's lockfiles and
/// pins from its hash.
fn none_used(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        if !job.no_toolchains() {
            continue;
        }
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let mut found: Vec<(&'static str, String, Vec<String>)> = Vec::new();
        for module in &job.modules {
            if let Ok(spec) = crate::modules::spec(&module.name)
                && !spec.family.is_empty()
            {
                let path = ["workflows", workflow, "jobs", id, "modules"].map(str::to_string);
                found.push((
                    spec.family,
                    format!("module `{}`", module.name),
                    path.to_vec(),
                ));
            }
        }
        let texts = match step_texts(config, id, job) {
            Ok(texts) => texts,
            Err(error) => {
                errors.push(unreadable(id, job, &error));
                continue;
            }
        };
        for (owner, at, index, text) in texts {
            for (family, word) in scan(&[(owner, text)]) {
                let mut path: Vec<String> = at.iter().map(|part| part.to_string()).collect();
                path.push(index.to_string());
                found.push((family, word, path));
            }
        }
        let mut refused = std::collections::BTreeSet::new();
        for (family, word, path) in found {
            if crate::inputs::narrow::pin_listed(job, family) || !refused.insert(family) {
                continue;
            }
            let pins = crate::inputs::narrow::pins(family);
            let fix = match pins.is_empty() {
                false => {
                    let pins: Vec<String> = pins.iter().map(|pin| format!("`/{pin}`")).collect();
                    format!(
                        "List {} in the job's `inputs` if the job uses {family}'s pin but not its lockfiles, or list the toolchain (`toolchains: [{family}]`).",
                        pins.join(" or ")
                    )
                }
                true => format!(
                    "List the toolchain (`toolchains: [{family}]`): {family} has no pin to list instead."
                ),
            };
            let path: Vec<&str> = path.iter().map(String::as_str).collect();
            errors.push(
                ConfigError::new(
                    ErrorCode::UnlistedToolchain,
                    format!(
                        "job `{id}` says `toolchains: none`, but {word} runs {family}: a change to {family}'s lockfiles and pins wouldn't rerun the job"
                    ),
                )
                .at(&path)
                .suggest(fix),
            );
        }
    }
    errors
}
