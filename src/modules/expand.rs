//! Modules applied to jobs: the steps they add when generating, and what they add to a job's
//! hash.
mod github;

use super::{Context, Expansion, Module, add_to_job, load};
use crate::inputs::canonical_json;
use crate::schema::{CigenConfig, Job, Step, placement};
use anyhow::{Context as _, Result, bail};
use github::expand_for;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What a job's modules add to its hash.
#[derive(Debug, Default, PartialEq)]
pub struct JobModules {
    /// `(module:<position>:<name>, canonical JSON of its parameters and expansions)`.
    pub entries: Vec<(String, String)>,
    /// Patterns of the files the modules contribute, relative to the project root, sorted.
    pub inputs: Vec<String>,
    /// A short digest of the steps the modules generate for each provider (not their
    /// parameters), which generated configs pass to `cigen hash`: it differs from the generated
    /// one only when regenerating would change the CI config. Empty when the job uses no
    /// modules.
    pub digest: String,
    /// Pins the hash resolves (`toolchain: stable`), sorted. Not in `digest`: a generated
    /// config doesn't change when a channel releases, only the hash does.
    pub floating: Vec<crate::hashing::floating::FloatingPin>,
    /// The commands of the `run:` steps the modules add (the node module's `npm ci`).
    pub runs: Vec<String>,
}

/// The hash entries, inputs and digest of `job_id`'s modules. Each entry holds the module's
/// resolved parameters and its expansion for every provider the config names, so any change
/// to what the job runs changes the hash.
pub fn for_job(config: &CigenConfig, job_id: &str, project_root: &Path) -> Result<JobModules> {
    let job = config
        .jobs
        .get(job_id)
        .with_context(|| format!("Job '{job_id}' not found"))?;
    let loaded = load_all(config, job_id, job, project_root)?;
    let mut result = JobModules::default();
    let mut inputs = BTreeSet::new();
    let mut generated = Vec::new();
    for (position, (name, module)) in loaded.iter().enumerate() {
        let mut expansions = BTreeMap::new();
        for provider in &config.providers {
            let expansion = expand_for(module.as_ref(), provider, job)
                .with_context(|| context(job_id, name))?;
            result.runs.extend(
                (expansion.before.iter().chain(&expansion.after)).filter_map(|step| match step {
                    crate::schema::Step::Run(run) => Some(run.run.command().to_string()),
                    _ => None,
                }),
            );
            expansions.insert(provider.clone(), expansion);
        }
        let label = format!("module:{position}:{name}");
        generated.push((
            label.clone(),
            canonical_json(&serde_json::json!(expansions))?,
        ));
        let entry = serde_json::json!({
            "params": module.resolved(),
            "expansions": expansions,
        });
        result.entries.push((label, canonical_json(&entry)?));
        inputs.extend(module.inputs());
        result.floating.extend(
            module
                .floating(project_root, &config.providers)
                .with_context(|| context(job_id, name))?,
        );
    }
    // Where `- modules:` steps place the modules changes the generated steps' order, so it's in
    // the digest; a job with no marker digests as before.
    let places = placement::placements(job);
    if !places.is_empty() {
        generated.push((
            "placement".to_string(),
            canonical_json(&serde_json::json!(places))?,
        ));
    }
    result.floating.sort();
    result.floating.dedup();
    result.inputs = inputs.into_iter().collect();
    result.digest = digest(&generated);
    Ok(result)
}

/// The lockfiles `job_id`'s modules would read and the project doesn't have
/// ([`super::lockfile_note`]). Not part of the hash.
pub fn missing_lockfiles(
    config: &CigenConfig,
    job_id: &str,
    project_root: &Path,
) -> Result<Vec<super::lockfile_note::MissingLockfile>> {
    let job = config
        .jobs
        .get(job_id)
        .with_context(|| format!("Job '{job_id}' not found"))?;
    let loaded = load_all(config, job_id, job, project_root)?;
    Ok(loaded
        .iter()
        .filter_map(|(_, module)| module.missing_lockfile(project_root))
        .collect())
}

/// Adds each job's module steps around its own steps, for `provider`, and records the digest
/// its generated hash step passes on. Modules expand in the order listed: each one's steps go
/// where a `- modules:` step places it, else before the job's own; the steps they add after the
/// job's own come in reverse order.
pub fn expand_jobs(config: &mut CigenConfig, provider: &str, project_root: &Path) -> Result<()> {
    let ids: Vec<String> = config
        .jobs
        .iter()
        .filter(|(_, job)| !job.modules.is_empty())
        .map(|(id, _)| id.clone())
        .collect();
    for id in ids {
        let digest = for_job(config, &id, project_root)?.digest;
        // The steps each placement adds: `None` is before the job's own steps, `Some(index)`
        // at the `- modules:` step with that index.
        let mut placed: BTreeMap<Option<usize>, Vec<Step>> = BTreeMap::new();
        let mut after = Vec::new();
        let mut services = Vec::new();
        let loaded = load_all(config, &id, &config.jobs[&id], project_root)?;
        let job = config.jobs.get_mut(&id).expect("listed above");
        let places = placement::placements(job);
        for (name, module) in loaded {
            let Expansion {
                before: steps_before,
                after: steps_after,
                services: added,
                github_job,
            } = expand_for(module.as_ref(), provider, job).with_context(|| context(&id, &name))?;
            debug_assert_eq!(
                shell_steps(&steps_after),
                (super::spec(&name)?.ends_with_shell.iter())
                    .filter(|(at, _)| *at == provider)
                    .map(|(_, step)| *step)
                    .collect::<Vec<_>>(),
                "module `{name}`'s `ends_with_shell` for {provider}"
            );
            let place = places.get(name.as_str()).copied();
            placed.entry(place).or_default().extend(steps_before);
            after.splice(0..0, steps_after);
            services.push((name, added, github_job));
        }
        let own = std::mem::take(&mut job.steps);
        // The indices of the steps modules add, which the strict grammar leaves out.
        let mut module_steps = BTreeSet::new();
        let mut steps = Vec::new();
        let mut add = |steps: &mut Vec<Step>, added: Vec<Step>| {
            module_steps.extend(steps.len()..steps.len() + added.len());
            steps.extend(added);
        };
        add(&mut steps, placed.remove(&None).unwrap_or_default());
        let mut placed_steps = BTreeSet::new();
        for (index, step) in own.into_iter().enumerate() {
            match step {
                Step::Modules { .. } => {
                    let added = placed.remove(&Some(index)).unwrap_or_default();
                    placed_steps.extend(steps.len()..steps.len() + added.len());
                    add(&mut steps, added)
                }
                step => steps.push(step),
            }
        }
        add(&mut steps, after);
        job.module_steps = module_steps;
        job.placed_module_steps = placed_steps;
        job.steps = steps;
        job.modules_digest = Some(digest);
        for (name, added, github_job) in services {
            let job = config.jobs.get_mut(&id).expect("listed above");
            add_github_keys(job, github_job).with_context(|| context(&id, &name))?;
            add_to_job(config, &id, added).with_context(|| context(&id, &name))?;
        }
    }
    Ok(())
}

/// Sets the keys a module adds to the GitHub job on its `github:` passthrough, refusing one the
/// job (or an earlier module) already sets: two owners of one key would silently lose one.
fn add_github_keys(job: &mut Job, keys: serde_yaml::Mapping) -> Result<()> {
    if keys.is_empty() {
        return Ok(());
    }
    for (key, value) in keys {
        if job
            .github
            .as_ref()
            .is_some_and(|github| github.contains_key(&key))
        {
            bail!(
                "the module sets the GitHub job's `{}`, and the job already sets it; remove it from the job's `github:`",
                key.as_str().unwrap_or("?")
            );
        }
        if let Some(name) = key.as_str() {
            job.module_github_keys.insert(name.to_string());
        }
        job.github
            .get_or_insert_with(Default::default)
            .insert(key, value);
    }
    Ok(())
}

fn load_all(
    config: &CigenConfig,
    job_id: &str,
    job: &Job,
    root: &Path,
) -> Result<Vec<(String, Box<dyn Module>)>> {
    let hashed = crate::skip_flow::skip_flow(config, job_id, "github").is_ok();
    let mut loaded: Vec<(String, Box<dyn Module>)> = Vec::new();
    let mut seen = BTreeSet::new();
    for module in &job.modules {
        let spec = super::spec(&module.name).with_context(|| context(job_id, &module.name))?;
        for required in spec.requires {
            if !loaded.iter().any(|(name, _)| name == required) {
                bail!(
                    "{}: it needs the `{required}` module; list `{required}` before it in the job's `modules:`",
                    context(job_id, &module.name)
                );
            }
        }
        let job_context = Context {
            root,
            image: &job.image,
            job: job_id,
            hashed,
            env: super::job_env(config, job),
        };
        let configured =
            load(module, &job_context).with_context(|| context(job_id, &module.name))?;
        let path = configured.resolved()["path"].to_string();
        if !seen.insert((module.name.clone(), path.clone())) {
            if path == "null" {
                bail!(
                    "{}: it's listed twice; list it once",
                    context(job_id, &module.name)
                );
            }
            bail!(
                "{}: it's listed twice with `path: {}`; list a module twice only with different paths",
                context(job_id, &module.name),
                path.trim_matches('"')
            );
        }
        loaded.push((module.name.clone(), configured));
    }
    Ok(loaded)
}

fn context(job_id: &str, module: &str) -> String {
    format!("job `{job_id}`, module `{module}`")
}

fn digest(entries: &[(String, String)]) -> String {
    if entries.is_empty() {
        return String::new();
    }
    let mut hasher = Sha256::new();
    for (label, json) in entries {
        hasher.update(label.as_bytes());
        hasher.update([0]);
        hasher.update(json.as_bytes());
        hasher.update([0]);
    }
    hex::encode(hasher.finalize())[..16].to_string()
}

#[cfg(test)]
mod tests;

/// The names of the `run:` steps among `steps`, which run in the job's shell.
fn shell_steps(steps: &[Step]) -> Vec<&str> {
    (steps.iter())
        .filter_map(|step| match step {
            Step::Run(run) => Some(run.name.as_deref().unwrap_or_default()),
            _ => None,
        })
        .collect()
}
