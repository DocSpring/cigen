//! Inputs cigen derives for a job, on top of the `inputs` it declares. Missing one is a false
//! skip, so every rule here errs towards including too much: an extra input costs a rerun, a
//! missing one turns a real failure into a green check.
//!
//! - **Commands** the job uses, and the commands those use.
//! - **Services** the job names, as defined in the top-level `services`.
//! - **Top-level provider blocks** (`github:`, `circleci:`), which shape every generated job.
//! - **Files its steps name**: any word in a step (a run command, an action's inputs) that is a
//!   path to a file in the project, such as `sh scripts/test.sh` or
//!   `require('./.github/wait-for-checks.js')`. A local action (`uses: ./path`) brings every file
//!   in its directory. Files those files mention are not followed.
//! - **Toolchain pins and lockfiles** in the project root (`rust-toolchain.toml`, `.ruby-version`,
//!   `Cargo.lock`, `pnpm-lock.yaml`, and so on), `package.json`'s `packageManager` and every
//!   tracked `package.json` (its scripts are what `npm run` runs), by toolchain family
//!   (`families`). Every job gets every family unless it sets `narrow_inputs`;
//!   a narrowed job gets the families it visibly uses (`narrow`), with their files in each
//!   directory their commands ran in and the directories above. `.tool-versions` and mise's
//!   config files pin any tool, so every job gets them.
//! - **Modules**: each module's resolved parameters and its steps for every provider, and the
//!   files it contributes (see `crate::modules`).

mod families;
mod files;
mod narrow;
mod packages;
mod shell;

pub use families::{FAMILIES, Family, SHARED_PINS, family};
use files::files_named;
pub(crate) use files::project_path;
pub use narrow::FamilyChoice;

use crate::schema::{CigenConfig, Job};
use anyhow::{Context, Result};
use packages::{PACKAGE_FILES, package_manager};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// What a job depends on beyond its declared `inputs`.
#[derive(Debug, Default, PartialEq)]
pub struct Derived {
    /// Parts of the config, as `(label, canonical JSON)`, sorted by label.
    pub config: Vec<(String, String)>,
    /// Files relative to the project root, sorted.
    pub files: Vec<String>,
    /// Patterns, relative to the project root, of tracked files: those the job's modules
    /// contribute, and every `package.json`.
    pub patterns: Vec<String>,
    /// The digest of the job's module expansions (see `crate::modules::for_job`).
    pub modules_digest: String,
    /// Each toolchain family, whether the job gets its files, and why.
    pub families: Vec<FamilyChoice>,
}

/// The inputs `job_id` depends on beyond its declared `inputs`. `project_root` is the directory
/// its steps run in, where file paths in steps are looked up.
pub fn derive(config: &CigenConfig, job_id: &str, project_root: &Path) -> Result<Derived> {
    let job = config
        .jobs
        .get(job_id)
        .with_context(|| format!("Job '{job_id}' not found"))?;
    let mut derived = Derived::default();

    let commands = commands_used(config, job)?;
    for name in &commands {
        derived.config.push((
            format!("command:{name}"),
            canonical_json(&config.commands[name])?,
        ));
    }
    for name in &job.services {
        if let Some(definition) = config.services.get(name.as_str()) {
            derived
                .config
                .push((format!("service:{name}"), canonical_json(definition)?));
        }
    }
    for (provider, block) in [("github", &config.github), ("circleci", &config.circleci)] {
        if let Some(block) = block {
            derived
                .config
                .push((format!("provider:{provider}"), canonical_json(block)?));
        }
    }
    let modules = crate::modules::for_job(config, job_id, project_root)?;
    derived.config.extend(modules.entries);
    derived.patterns = modules.inputs;
    derived.modules_digest = modules.digest;
    let narrow_inputs = job.narrow_inputs.unwrap_or(config.narrow_inputs);
    let choices = narrow::choose(config, job, &commands, project_root, narrow_inputs)?;
    derived.families = choices.families;
    let included = |name: &str| {
        derived
            .families
            .iter()
            .any(|choice| choice.family == name && choice.included)
    };
    if narrow_inputs {
        derived
            .config
            .push(("narrow_inputs".to_string(), "true".to_string()));
    }
    if included("node") {
        derived
            .patterns
            .extend(PACKAGE_FILES.iter().map(|p| p.to_string()));
    }
    if included("node")
        && let Some(manager) = package_manager(project_root)?
    {
        derived
            .config
            .push(("package.json:packageManager".to_string(), manager));
    }
    derived.config.sort();

    let mut files = BTreeSet::new();
    let mut steps = vec![serde_json::to_value(&job.steps)?];
    for name in &commands {
        steps.push(serde_json::to_value(&config.commands[name].steps)?);
    }
    for value in &steps {
        files_named(value, project_root, &mut files)?;
    }
    files.extend(choices.files_read.iter().cloned());
    // Pins and lockfiles in the root, and in each directory a family's commands ran in and the
    // directories above it, where the toolchain looks for them too.
    let mut pins: BTreeSet<(String, &str)> = BTreeSet::new();
    for family in FAMILIES.iter().filter(|family| included(family.name)) {
        let dirs = choices
            .family_dirs
            .iter()
            .filter(|(name, _)| *name == family.name)
            .flat_map(|(_, dir)| ancestors(dir));
        for dir in std::iter::once(String::new()).chain(dirs) {
            for pin in family.files.iter().chain(SHARED_PINS) {
                pins.insert((dir.clone(), pin));
            }
        }
    }
    for pin in SHARED_PINS {
        pins.insert((String::new(), pin));
    }
    for (dir, pin) in pins {
        let path = if dir.is_empty() {
            (*pin).to_string()
        } else {
            format!("{dir}/{pin}")
        };
        if project_root.join(&path).is_file() {
            files.insert(path);
        }
    }
    derived.files = files.into_iter().collect();
    Ok(derived)
}

/// `dir` and the directories above it, short of the root: `web/app` gives `web/app` and `web`.
fn ancestors(dir: &str) -> Vec<String> {
    let parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    (1..=parts.len()).map(|n| parts[..n].join("/")).collect()
}

/// Commands the job's steps use, directly or through other commands. A step uses a command by
/// naming it, as a string (`- setup_db`) or a key (`- setup_db: {…}`); any string or key that
/// matches a command's name counts, wherever it is in the steps.
fn commands_used(config: &CigenConfig, job: &Job) -> Result<BTreeSet<String>> {
    let mut used = BTreeSet::new();
    let mut pending = vec![serde_json::to_value(&job.steps)?];
    while let Some(value) = pending.pop() {
        let mut words = BTreeSet::new();
        strings_and_keys(&value, &mut words);
        for word in words {
            if config.commands.contains_key(&word) && used.insert(word.clone()) {
                pending.push(serde_json::to_value(&config.commands[&word].steps)?);
            }
        }
    }
    Ok(used)
}

fn strings_and_keys(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => {
            out.insert(text.clone());
        }
        Value::Array(items) => items.iter().for_each(|item| strings_and_keys(item, out)),
        Value::Object(map) => {
            for (key, item) in map {
                out.insert(key.clone());
                strings_and_keys(item, out);
            }
        }
        _ => {}
    }
}

/// JSON with object keys sorted, so equal values always hash the same.
pub fn canonical_json(value: &impl Serialize) -> Result<String> {
    let value = sort_keys(serde_json::to_value(value)?);
    serde_json::to_string(&value).context("Failed to serialize canonical JSON")
}

fn sort_keys(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> =
                map.into_iter().map(|(k, v)| (k, sort_keys(v))).collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(entries.into_iter().collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sort_keys).collect()),
        other => other,
    }
}
