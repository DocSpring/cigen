//! Inputs cigen derives for a job, on top of the `inputs` it declares. Missing one is a false
//! skip, so every rule here errs towards including too much: an extra input costs a rerun, a
//! missing one turns a real failure into a green check.
//!
//! - **Commands** the job uses, and the commands those use.
//! - **Services** the job names, as defined in the top-level `services`.
//! - **Top-level provider blocks** (`github:`, `circleci:`), which shape every generated job.
//! - **Files its steps name**: any word in a step (a run command, an action's inputs) that is a
//!   path to a file in the project, such as `sh scripts/test.sh` or
//!   `require('./.github/wait-for-checks.js')`. A word is looked up from the project root and
//!   from every directory the step may start in: its `working-directory` (GitHub) or
//!   `working_directory` (a CircleCI run step), GitHub's `defaults.run.working-directory` (the
//!   job's, its workflow's or the top-level `github:` block's), and each directory a `cd` or
//!   `pushd` in the step names. A directory given by an expression or a variable can't be
//!   followed. A local action (`uses: ./path`) brings every file in its directory. Files those
//!   files mention are not followed.
//! - **Toolchain pins and lockfiles** in the project root (`rust-toolchain.toml`, `.ruby-version`,
//!   `Cargo.lock`, `pnpm-lock.yaml`, and so on), `package.json`'s `packageManager`, and every
//!   tracked `package.json` (its scripts are what `npm run` runs), for every job: cigen can't
//!   tell which tools a step runs.
//! - **Modules**: each module's resolved parameters and its steps for every provider, and the
//!   files it contributes (see `crate::modules`).

mod packages;
mod paths;

use crate::schema::{CigenConfig, Job};
use anyhow::{Context, Result, bail};
pub use packages::PACKAGE_FILES;
use packages::package_manager;
pub(crate) use paths::project_path;
use paths::{cd_targets, default_working_directory, directory, resolve, words};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::Path;

/// Toolchain version files, hashed into every job that has them in its project root.
pub const TOOLCHAIN_PINS: &[&str] = &[
    ".go-version",
    ".java-version",
    ".mise.toml",
    ".node-version",
    ".nvmrc",
    ".python-version",
    ".ruby-version",
    ".terraform-version",
    ".tool-versions",
    "mise.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
];

/// Lockfiles, hashed into every job that has them in its project root.
pub const LOCKFILES: &[&str] = &[
    "Cargo.lock",
    "Gemfile.lock",
    "Pipfile.lock",
    "bun.lock",
    "bun.lockb",
    "composer.lock",
    "go.sum",
    "package-lock.json",
    "pnpm-lock.yaml",
    "poetry.lock",
    "uv.lock",
    "yarn.lock",
];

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
    /// Pins whose toolchain the hash resolves (see `crate::hashing::floating`).
    pub floating: Vec<crate::hashing::floating::FloatingPin>,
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
    // A service the config doesn't define would be hashed as nothing, while the job still runs
    // whatever a provider renders under that name: a false skip waiting to happen.
    for name in &job.services {
        let Some(definition) = config.services.get(name.as_str()) else {
            bail!(
                "job `{job_id}` names service `{name}`, which isn't defined under the top-level `services`; define it there, or use the services module in this job"
            );
        };
        derived
            .config
            .push((format!("service:{name}"), canonical_json(definition)?));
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
    derived.floating = modules.floating;
    derived
        .patterns
        .extend(PACKAGE_FILES.iter().map(|p| p.to_string()));
    if let Some(manager) = package_manager(project_root)? {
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
    // Where a step starts when it doesn't say: the root, and any default working directory.
    let workflow = job
        .workflow
        .as_ref()
        .and_then(|name| config.workflows.get(name));
    let mut dirs = vec![String::new()];
    dirs.extend(
        [
            job.github.as_ref(),
            workflow.and_then(|workflow| workflow.github.as_ref()),
            config.github.as_ref(),
        ]
        .into_iter()
        .filter_map(default_working_directory),
    );
    for value in &steps {
        files_named(value, project_root, &dirs, &mut files)?;
    }
    for pin in TOOLCHAIN_PINS.iter().chain(LOCKFILES) {
        if project_root.join(pin).is_file() {
            files.insert((*pin).to_string());
        }
    }
    derived.files = files.into_iter().collect();
    Ok(derived)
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

/// Adds every file in the project that a string in `value` names, from the root or any of
/// `dirs` (project directories, `""` for the root) or the directories a step in it starts in.
fn files_named(
    value: &Value,
    root: &Path,
    dirs: &[String],
    files: &mut BTreeSet<String>,
) -> Result<()> {
    match value {
        Value::String(text) => {
            let mut starts = dirs.to_vec();
            for target in cd_targets(text) {
                for dir in dirs {
                    starts.extend(directory(dir, target));
                }
            }
            for word in words(text) {
                for dir in &starts {
                    let Some(relative) = resolve(dir, word) else {
                        continue;
                    };
                    if root.join(&relative).is_file() {
                        files.insert(relative);
                    }
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                files_named(item, root, dirs, files)?;
            }
        }
        Value::Object(map) => {
            local_action(map, root, files)?;
            // A step's own working directory, from wherever it could start.
            let mut dirs = dirs.to_vec();
            for key in ["working-directory", "working_directory"] {
                if let Some(Value::String(own)) = map.get(key) {
                    let found: Vec<String> =
                        dirs.iter().filter_map(|dir| directory(dir, own)).collect();
                    dirs.extend(found);
                }
            }
            for item in map.values() {
                files_named(item, root, &dirs, files)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// `uses: ./path/to/action` depends on every file in the action's directory.
fn local_action(map: &Map<String, Value>, root: &Path, files: &mut BTreeSet<String>) -> Result<()> {
    let Some(Value::String(uses)) = map.get("uses") else {
        return Ok(());
    };
    let Some(relative) = uses.strip_prefix("./").and_then(project_path) else {
        return Ok(());
    };
    let dir = root.join(&relative);
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in walkdir::WalkDir::new(&dir).sort_by_file_name() {
        let entry = entry?;
        if entry.file_type().is_file() {
            let path = entry.path().strip_prefix(root)?;
            files.insert(path.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests;
