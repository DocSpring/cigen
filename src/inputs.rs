//! Inputs cigen derives for a job, on top of the `inputs` it declares. Missing one is a false
//! skip, so every rule here errs towards including too much: an extra input costs a rerun, a
//! missing one turns a real failure into a green check.
//!
//! - **Commands** the job uses, and the commands those use.
//! - **Services** the job names, as defined in the top-level `services`, with the version of how
//!   the providers render them ([`SERVICE_RENDERING`]).
//! - **Top-level provider blocks** (`github:`, `circleci:`), which shape every generated job.
//! - **Files its steps name**: any word in a step (a run command, an action's inputs) that is a
//!   path to a file in the project, such as `sh scripts/test.sh` or
//!   `require('./.github/wait-for-checks.js')`. A word is looked up from the project root and
//!   from every directory the step may start in: its `working-directory` (GitHub) or
//!   `working_directory` (a CircleCI run step), GitHub's `defaults.run.working-directory` (the
//!   job's, its workflow's or the top-level `github:` block's), and each directory a `cd` or
//!   `pushd` in the step names (each from wherever the step may be by then; see `steps`). The
//!   workspace written as `${{ github.workspace }}`, `$GITHUB_WORKSPACE` or the CircleCI job's
//!   `working_directory` counts as the root. A job with a directory cigen can't place (a
//!   variable, an expression, a glob, a path outside the project) always runs
//!   (`crate::skip_flow`). A local action (`uses: ./path` or `$/path`) brings every file in its
//!   directory and what its `action.yml` names, and a `uses:` cigen can't place makes the job
//!   always run (see `named`). Files other files mention are not followed.
//! - **Toolchain pins and lockfiles** in the project root (`rust-toolchain.toml`, `.ruby-version`,
//!   `Cargo.lock`, `pnpm-lock.yaml`, and so on), `package.json`'s `packageManager`, and every
//!   tracked `package.json` (its scripts are what `npm run` runs), for every job: cigen can't
//!   tell which tools a step runs.
//! - **Modules**: each module's resolved parameters and its steps for every provider, and the
//!   files it contributes (see `crate::modules`).

mod canonical;
pub mod families;
mod images;
mod named;
pub mod narrow;
mod packages;
mod paths;
mod real_path;
mod shared_pins;
use real_path::real_path;
mod steps;
mod unplaced;

use crate::schema::{CigenConfig, Job};
use anyhow::{Context, Result, bail};
pub use canonical::canonical_json;
pub use packages::PACKAGE_FILES;
use packages::package_manager;
use paths::words;
pub(crate) use paths::{project_path, refusal_hint};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
pub(crate) use steps::github_matrix_values;
pub use unplaced::{unplaced_directories, unplaced_instances};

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
    /// Those of `patterns` only a step adds: the globs a `compgen -G` lists.
    pub step_patterns: Vec<String>,
    /// The digest of the job's module expansions (see `crate::modules::for_job`).
    pub modules_digest: String,
    /// Pins whose toolchain the hash resolves (see `crate::hashing::floating`).
    pub floating: Vec<crate::hashing::floating::FloatingPin>,
    /// Which toolchains' lockfiles and pins are among `files`, and why (see [`narrow`]).
    pub narrowing: narrow::Narrowing,
}

/// How the providers render a top-level service's definition, hashed with it: bumped when one
/// starts rendering a key it dropped, so a job that passed without that key reruns once rather
/// than skipping while it fails. 2: CircleCI renders `entrypoint` and `command` (#494).
pub(crate) const SERVICE_RENDERING: u32 = 2;

/// The inputs `job_id` depends on beyond its declared `inputs`. `project_root` is the directory
/// its steps run in, where file paths in steps are looked up.
pub fn derive(config: &CigenConfig, job_id: &str, project_root: &Path) -> Result<Derived> {
    let job = config
        .jobs
        .get(job_id)
        .with_context(|| format!("Job '{job_id}' not found"))?;
    // Nothing may write files or the index while derive runs: each repository's listing is read
    // once for every path a step names (inside an outer snapshot, replay's or `cigen hash`'s and
    // `cigen plan --github-hashes`'s, that one is reused).
    let _snapshot = crate::pathspec::Snapshot::begin();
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
        // A registry login doesn't change what runs, and rotating it mustn't rerun the job.
        let mut definition = definition.clone();
        if let serde_yaml::Value::Mapping(map) = &mut definition {
            map.remove("credentials");
        }
        let entry = serde_json::json!({ "definition": definition, "rendering": SERVICE_RENDERING });
        derived
            .config
            .push((format!("service:{name}"), canonical_json(&entry)?));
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
    derived.floating.extend(images::pins(config, job_id, job));
    derived.floating.sort();
    derived.floating.dedup();

    let submodules: Vec<String> = crate::pathspec::submodule_pins(project_root)?
        .into_keys()
        .map(|path| crate::pathspec::slash(&path))
        .collect();
    let mut walk = steps::Walk::new(Some(project_root)).with_submodules(submodules.clone());
    walk.job(config, job, &commands)?;
    // Local actions, and what can't be hashed in them (`named`).
    let named = named_in_steps(config, job, &commands, project_root, submodules)?;
    use crate::hashing::floating::FloatingPin;
    // What the walk couldn't place: from the config alone, the job has no skip flow already
    // (`unplaced_directories`); what only the checkout shows (a `..` after a symbolic link)
    // makes it unhashable here, so it runs.
    derived.floating.extend(
        (named.unhashable.into_iter())
            .chain(walk.unplaced.iter().cloned())
            .map(FloatingPin::unhashable),
    );
    derived
        .floating
        .extend(named.actions.into_iter().map(FloatingPin::action));
    derived
        .floating
        .extend(named.images.into_iter().map(FloatingPin::image));
    let mut files = named.files;
    files.extend(walk.files);
    derived.step_patterns = (walk.patterns.iter())
        .filter(|pattern| !derived.patterns.contains(pattern))
        .cloned()
        .collect();
    derived.patterns.extend(walk.patterns);
    let mut steps: Vec<&crate::schema::Step> = job.steps.iter().collect();
    steps.extend(
        commands
            .iter()
            .flat_map(|name| &config.commands[name].steps),
    );
    let texts = narrow::texts::gather(&steps, &files, project_root)?;
    derived.narrowing = narrow::choose(job, &texts);
    // Every `package.json` and the package manager's pin are node's: a job narrowed away from
    // node runs no package script.
    if derived.narrowing.includes("node") {
        derived
            .patterns
            .extend(PACKAGE_FILES.iter().map(|p| p.to_string()));
        if let Some(manager) = package_manager(project_root)? {
            derived
                .config
                .push(("package.json:packageManager".to_string(), manager));
        }
    }
    for pin in TOOLCHAIN_PINS.iter().chain(LOCKFILES) {
        // A narrowed job leaves out other families' toolchains from a file that pins any tool (#555).
        if derived.narrowing.narrowed && families::SHARED_PINS.contains(pin) {
            let part = shared_pins::part(project_root, pin, &derived.narrowing, &texts)?;
            derived.config.extend(part);
            continue;
        }
        if derived.narrowing.hashes(pin) && crate::tree::is_file(project_root, Path::new(pin))? {
            files.insert((*pin).to_string());
        }
    }
    derived.config.sort();
    derived.files = files.into_iter().collect();
    Ok(derived)
}

/// What the steps of `job` and of the `commands` it uses name: files, actions, images.
fn named_in_steps<'a>(
    config: &CigenConfig,
    job: &Job,
    commands: &BTreeSet<String>,
    project_root: &'a Path,
    submodules: Vec<String>,
) -> Result<named::Named<'a>> {
    let mut steps = vec![serde_json::to_value(&job.steps)?];
    for name in commands {
        steps.push(serde_json::to_value(&config.commands[name].steps)?);
    }
    let mut named = named::Named::new(project_root, submodules);
    for value in &steps {
        named.steps(value)?;
    }
    Ok(named)
}

/// Whether hashing `job_id` resolves an action's tag or branch (`uses: owner/repo@v1`, in its
/// steps or a local action's), so a plan hands the job the commits it resolved. When cigen
/// can't tell (the job or a local action can't be read), it says yes: the plan's output is then
/// only empty.
pub fn resolves_action_refs(config: &CigenConfig, job_id: &str, project_root: &Path) -> bool {
    let Some(job) = config.jobs.get(job_id) else {
        return true;
    };
    let submodules = crate::pathspec::submodule_pins(project_root).map(|pins| {
        pins.into_keys()
            .map(|path| crate::pathspec::slash(&path))
            .collect()
    });
    commands_used(config, job)
        .and_then(|commands| named_in_steps(config, job, &commands, project_root, submodules?))
        .ok()
        .is_none_or(|named| !named.actions.is_empty())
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

#[cfg(test)]
mod tests;
