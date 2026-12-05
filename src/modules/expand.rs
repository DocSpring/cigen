//! Modules applied to jobs: the steps they add when generating, and what they add to a job's
//! hash.
mod github;

use super::{Context, Expansion, Module, add_to_job, load};
use crate::inputs::canonical_json;
use crate::schema::{CigenConfig, Job};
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
    result.floating.sort();
    result.floating.dedup();
    result.inputs = inputs.into_iter().collect();
    result.digest = digest(&generated);
    Ok(result)
}

/// Adds each job's module steps around its own steps, for `provider`, and records the digest
/// its generated hash step passes on. Modules expand in the order listed; the steps they add
/// after the job's own come in reverse order.
pub fn expand_jobs(config: &mut CigenConfig, provider: &str, project_root: &Path) -> Result<()> {
    let ids: Vec<String> = config
        .jobs
        .iter()
        .filter(|(_, job)| !job.modules.is_empty())
        .map(|(id, _)| id.clone())
        .collect();
    for id in ids {
        let digest = for_job(config, &id, project_root)?.digest;
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut services = Vec::new();
        let loaded = load_all(config, &id, &config.jobs[&id], project_root)?;
        let job = config.jobs.get_mut(&id).expect("listed above");
        for (name, module) in loaded {
            let Expansion {
                before: steps_before,
                after: steps_after,
                services: added,
            } = expand_for(module.as_ref(), provider, job).with_context(|| context(&id, &name))?;
            before.extend(steps_before);
            after.splice(0..0, steps_after);
            services.push((name, added));
        }
        let own = std::mem::take(&mut job.steps);
        job.module_steps = (before.len(), after.len());
        job.steps = before.into_iter().chain(own).chain(after).collect();
        job.modules_digest = Some(digest);
        for (name, added) in services {
            add_to_job(config, &id, added).with_context(|| context(&id, &name))?;
        }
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
mod tests {
    use super::*;
    use crate::schema::Step;

    fn config(project: &Path, providers: &[&str]) -> CigenConfig {
        std::fs::write(project.join("Cargo.toml"), "").unwrap();
        std::fs::create_dir_all(project.join("tool")).unwrap();
        std::fs::write(project.join("tool/Cargo.toml"), "").unwrap();
        let job: Job = serde_yaml::from_str(
            "modules: [rust, { rust: { path: tool, cache: false } }]\nsteps:\n  - run: cargo test\n",
        )
        .unwrap();
        CigenConfig {
            providers: providers.iter().map(|p| p.to_string()).collect(),
            jobs: BTreeMap::from([("test".to_string(), job)]),
            ..Default::default()
        }
    }

    fn label(step: &Step) -> String {
        match step {
            Step::Run(run) => run.run.command().lines().next().unwrap().to_string(),
            Step::RestoreCache { .. } => "restore".to_string(),
            Step::SaveCache { .. } => "save".to_string(),
            Step::Uses(uses) => uses.uses.split('@').next().unwrap().to_string(),
            Step::Custom(_) => "custom".to_string(),
        }
    }

    #[test]
    fn modules_wrap_the_job_steps_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = config(dir.path(), &["circleci"]);
        expand_jobs(&mut config, "circleci", dir.path()).unwrap();
        let job = &config.jobs["test"];
        let steps: Vec<String> = job.steps.iter().map(label).collect();
        assert_eq!(
            steps,
            [
                "rustup toolchain install stable --profile minimal",
                "restore",
                "cd tool",
                "cargo test",
                "save",
            ]
        );
        assert_eq!(job.modules_digest.as_deref().map(str::len), Some(16));
    }

    #[test]
    fn the_hash_entries_hold_every_providers_expansion() {
        let dir = tempfile::tempdir().unwrap();
        let both = for_job(
            &config(dir.path(), &["circleci", "github"]),
            "test",
            dir.path(),
        )
        .unwrap();
        assert_eq!(both.entries.len(), 2);
        assert_eq!(both.entries[0].0, "module:0:rust");
        assert_eq!(both.entries[1].0, "module:1:rust");
        let entry = &both.entries[0].1;
        assert!(entry.contains("rustup toolchain install"), "{entry}");
        assert!(entry.contains("Swatinem/rust-cache@"), "{entry}");
        assert!(entry.contains("save_cache"), "{entry}");
        assert!(both.inputs.contains(&"tool/Cargo.lock".to_string()));

        // What a job runs for each provider is part of its hash.
        let github = for_job(&config(dir.path(), &["github"]), "test", dir.path()).unwrap();
        assert_ne!(github.digest, both.digest);
        assert_ne!(github.entries, both.entries);
    }

    /// The digest says whether regenerating would change the CI config: a version file the
    /// steps read changes the hash entries, not the digest; a parameter that changes the steps
    /// changes both.
    #[test]
    fn the_digest_covers_the_generated_steps_not_the_parameters() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("package.json"), "{}").unwrap();
        std::fs::write(dir.path().join(".nvmrc"), "22\n").unwrap();
        let node = |cache: bool| {
            let job: Job = serde_yaml::from_str(&format!(
                "modules: [{{ node: {{ package_manager: npm, install: false, cache: {cache} }} }}]\n\
                 steps: [{{ run: npm test }}]\n"
            ))
            .unwrap();
            CigenConfig {
                providers: vec!["github".to_string()],
                jobs: BTreeMap::from([("test".to_string(), job)]),
                ..Default::default()
            }
        };
        let before = for_job(&node(false), "test", dir.path()).unwrap();
        std::fs::write(dir.path().join(".nvmrc"), "20\n").unwrap();
        let bumped = for_job(&node(false), "test", dir.path()).unwrap();
        assert_ne!(bumped.entries, before.entries);
        assert_eq!(bumped.digest, before.digest);

        std::fs::write(dir.path().join("package-lock.json"), "{}").unwrap();
        let cached = for_job(&node(true), "test", dir.path()).unwrap();
        assert_ne!(cached.digest, bumped.digest);
    }

    #[test]
    fn a_job_without_modules_adds_nothing() {
        let mut config = CigenConfig::default();
        config.jobs.insert(
            "plain".to_string(),
            serde_yaml::from_str("steps: [{ run: make }]").unwrap(),
        );
        let modules = for_job(&config, "plain", Path::new(".")).unwrap();
        assert_eq!(modules, JobModules::default());
    }

    #[test]
    fn a_module_that_needs_another_must_come_after_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            "{\"devDependencies\": {\"@playwright/test\": \"1.49.0\"}}",
        )
        .unwrap();
        std::fs::write(dir.path().join("package-lock.json"), "{}").unwrap();
        std::fs::write(dir.path().join(".nvmrc"), "22\n").unwrap();
        for (modules, ok) in [
            ("[playwright]", false),
            ("[playwright, node]", false),
            ("[node, playwright]", true),
        ] {
            let job: Job =
                serde_yaml::from_str(&format!("modules: {modules}\nsteps: []\n")).unwrap();
            let config = CigenConfig {
                providers: vec!["github".to_string()],
                jobs: BTreeMap::from([("e2e".to_string(), job)]),
                ..Default::default()
            };
            let result = for_job(&config, "e2e", dir.path());
            if ok {
                result.unwrap();
            } else {
                let error = format!("{:#}", result.unwrap_err());
                assert!(
                    error.contains("list `node` before it in the job's `modules:`"),
                    "{modules}: {error}"
                );
            }
        }
    }
}
