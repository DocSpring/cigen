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
//!   `working_directory` counts as the root. A step with a directory cigen can't place (a
//!   variable, an expression, a glob, a path outside the project) is refused (`trust`). A local
//!   action (`uses: ./path` or `$/path`) brings every file in its directory and what its
//!   `action.yml` names, and a `uses:` cigen can't place is refused too (see `named`). Under
//!   `strict_inputs`, a refusal no `trust_inputs` covers makes the job always run
//!   (`crate::skip_flow`). Files other files mention are not followed, except what Rust sources
//!   compile in (`compiled_in`) and what Ruby and shell files load (`loaded`).
//! - **Toolchain pins and lockfiles** in the project root (`rust-toolchain.toml`, `.ruby-version`,
//!   `Cargo.lock`, `pnpm-lock.yaml`, and so on), `package.json`'s `packageManager`, and every
//!   tracked `package.json` (its scripts are what `npm run` runs), for every job: cigen can't
//!   tell which tools a step runs.
//! - **Modules**: each module's resolved parameters and its steps for every provider, and the
//!   files it contributes (see `crate::modules`).

mod canonical;
mod checkout_path;
pub(crate) mod commands;
pub mod compiled_in;
mod dir_pins;
pub mod families;
mod images;
pub mod loaded;
mod mise_configs;
mod mise_env;
mod named;
pub mod narrow;
mod packages;
mod paths;
pub(crate) use paths::variable_changes_commands;
mod real_path;
mod shared_pins;
use real_path::real_path;
pub use steps::step_patterns::StepPattern;
mod steps;
pub mod trust;
mod unplaced;

use crate::schema::CigenConfig;
use anyhow::{Context, Result, bail};
pub use canonical::canonical_json;
pub(crate) use commands::commands_used;
pub use packages::PACKAGE_FILES;
use packages::package_manager;
use paths::words;
pub(crate) use paths::{download_run, leaves_outside, project_path, refusal_hint};
use std::path::Path;
pub use steps::{UNLISTED_RELEASE_CODE, unlisted_releases};
pub(crate) use steps::{dockerfile_references, github_matrix_values};
pub use unplaced::{refusals, unplaced_directories, unplaced_instances};

/// Toolchain version files, hashed into every job that has them in its project root.
pub const TOOLCHAIN_PINS: &[&str] = &[
    ".go-version",
    ".java-version",
    ".mise.local.toml",
    ".mise.toml",
    ".node-version",
    ".nvmrc",
    ".python-version",
    ".ruby-version",
    ".terraform-version",
    ".tool-versions",
    "mise.local.toml",
    "mise.lock",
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
    /// Those of `patterns` only a step adds, each with why and the step that added it (#905).
    pub step_patterns: std::collections::BTreeMap<String, StepPattern>,
    /// The digest of the job's module expansions (see `crate::modules::for_job`).
    pub modules_digest: String,
    /// Pins whose toolchain the hash resolves (see `crate::hashing::floating`).
    pub floating: Vec<crate::hashing::floating::FloatingPin>,
    /// Which toolchains' lockfiles and pins are among `files`, and why (see [`narrow`]).
    pub narrowing: narrow::Narrowing,
    /// What cigen refused in the job's steps and keys, where each came from and what became of
    /// it: trusted (`trust_inputs`), set aside (`strict_inputs: false`) or a reason it runs.
    pub refusals: Vec<trust::Refusal>,
    /// The project's submodules, relative to the root: those among `files` are hashed by their
    /// pins (`DerivedFile`'s `submodule pin`).
    pub submodules: Vec<String>,
    /// How each Docker build's context was read: the `.dockerignore` that narrowed it, or why
    /// its whole context counts (#894). Not hashed: the files are.
    pub docker_contexts: Vec<String>,
}

/// How the providers render a top-level service's definition, hashed with it: bumped when one
/// starts rendering a key it dropped, so a job that passed without that key reruns once rather
/// than skipping while it fails. 2: CircleCI renders `entrypoint` and `command` (#494).
pub(crate) const SERVICE_RENDERING: u32 = 2;

/// The parts of the config `job` (`job_id`) depends on beyond its own definition and its
/// modules, as `(label, canonical JSON)`: the commands it uses, its services and the provider
/// blocks. They go into its hash, and into its definition digest (`hashing::definition`).
pub(crate) fn config_entries(
    config: &CigenConfig,
    job_id: &str,
    job: &crate::schema::Job,
) -> Result<Vec<(String, String)>> {
    let mut entries = Vec::new();
    for name in &commands_used(config, job)? {
        entries.push((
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
        entries.push((format!("service:{name}"), canonical_json(&entry)?));
    }
    for (provider, block) in [("github", &config.github), ("circleci", &config.circleci)] {
        if let Some(block) = block {
            entries.push((format!("provider:{provider}"), canonical_json(block)?));
        }
    }
    // Taken out of the `github:` block by the loader, so hashed on its own: a mapping that
    // changes the platform the planner plans a job on reruns it.
    if !config.runner_labels.is_empty() {
        entries.push((
            "provider:github:runner_labels".to_string(),
            canonical_json(&config.runner_labels)?,
        ));
    }
    Ok(entries)
}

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
    let mut derived = Derived {
        config: config_entries(config, job_id, job)?,
        ..Derived::default()
    };
    let commands = commands_used(config, job)?;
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
    derived.submodules = submodules.clone();
    let mut walk = steps::Walk::new(Some(project_root)).with_submodules(submodules.clone());
    walk.uploads = steps::needed_uploads(config, job_id, Some(project_root));
    walk.modules_ran(&modules.runs);
    walk.job(config, job_id, job, &commands)?;
    // Local actions, and what can't be hashed in them (`named`), each from its step: only those
    // no trust covers, under `strict_inputs`, make the job run.
    let policy = trust::Policy::of(config, job_id, job);
    let (named, refused) =
        named::in_steps(config, job_id, job, &commands, project_root, submodules)?;
    let mut refusals = walk.refusals.clone();
    let mut unhashable = Vec::new();
    for (origin, why) in refused {
        let handling = policy.handling_of(&origin, &why);
        if handling.always_runs() {
            unhashable.push(why.clone());
        }
        refusals.push(trust::Refusal {
            origin,
            why,
            handling,
        });
    }
    use crate::hashing::floating::FloatingPin;
    // What the walk couldn't place: from the config alone, the job has no skip flow already
    // (`unplaced_directories`); what only the checkout shows (a `..` after a symbolic link)
    // makes it unhashable here, so it runs.
    derived.floating.extend(
        (unhashable.into_iter())
            .chain(walk.unplaced.iter().cloned())
            .map(FloatingPin::unhashable),
    );
    derived
        .floating
        .extend(named.actions.into_iter().map(FloatingPin::action));
    derived
        .floating
        .extend(named.images.into_iter().map(FloatingPin::image));
    derived.floating.extend(
        (named.remote.into_iter()).map(|(uses, given)| FloatingPin::action_images(uses, given)),
    );
    // The images the steps start containers from, as the job's own image is (#807).
    derived
        .floating
        .extend((walk.images.iter()).map(|reference| images::pin(job_id, reference)));
    derived.docker_contexts = walk.docker_contexts.iter().cloned().collect();
    let mut files = named.files;
    files.extend(walk.files);
    let step_dirs = walk.dirs;
    derived.step_patterns = (walk.pattern_reasons.into_iter())
        .filter(|(pattern, _)| !derived.patterns.contains(pattern))
        .collect();
    derived.patterns.extend(walk.patterns);
    refusals.sort();
    refusals.dedup();
    derived.refusals = refusals;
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
        // `mise.lock` holds no pins to leave out: it's hashed whole (#569).
        if derived.narrowing.narrowed && families::SHARED_PINS.contains(pin) && *pin != "mise.lock"
        {
            let part = shared_pins::part(project_root, pin, &derived.narrowing, &texts)?;
            derived.config.extend(part);
            continue;
        }
        if derived.narrowing.hashes(pin) && crate::tree::is_file(project_root, Path::new(pin))? {
            files.insert((*pin).to_string());
        }
    }
    // A mise monorepo task (`mise //server:install`) reads `server`'s configs from the root, as
    // a step placed there would (#569); `//...` reaches every directory.
    let tasks = mise_configs::task_dirs(&texts);
    let mut pin_dirs = step_dirs.clone();
    if let Some(tasks) = &tasks {
        pin_dirs.extend(tasks.from_root.iter().cloned());
        // `mise -C dir` reads `dir` from where the step runs: the root, or a step's directory.
        for dir in &tasks.from_step {
            pin_dirs.insert(dir.clone());
            pin_dirs.extend(
                (step_dirs.iter())
                    .map(|step| step.trim_matches('/').trim_start_matches("./"))
                    .filter(|step| !step.is_empty() && *step != ".")
                    .map(|step| format!("{step}/{dir}")),
            );
        }
    }
    dir_pins::add(project_root, &pin_dirs, &derived.narrowing, &mut files)?;
    // Every other config mise reads in those directories and the root (#569): `.miserc.toml`,
    // each `MISE_ENV`'s, and those under `.config/`, `mise/` and `.mise/`. The root's shared
    // pins stay narrowed above.
    let mut config_dirs = dir_pins::ancestors(&pin_dirs);
    config_dirs.insert(String::new());
    let mut mise_configs = match tasks {
        None => mise_configs::configs(project_root, None)?,
        Some(_) => mise_configs::configs(project_root, Some(&config_dirs))?,
    };
    // What `MISE_CONFIG_FILE` and the like send mise to (#934).
    let settings = mise_configs::settings(project_root, &job.env, &steps, &texts, &config_dirs)?;
    mise_configs.extend(settings.files);
    derived.patterns.extend(settings.patterns);
    derived.floating.extend(
        (settings.unplaced.into_iter()).map(crate::hashing::floating::FloatingPin::unhashable),
    );
    files.extend(
        (mise_configs.iter())
            .filter(|config| !families::SHARED_PINS.contains(&config.as_str()))
            .cloned(),
    );
    // What each mise config's `[env]` loads (#569), the root's whether or not the job narrows.
    let mut loaded = mise_env::Loaded::default();
    let configs: std::collections::BTreeSet<String> =
        (mise_env::CONFIGS.iter().map(ToString::to_string))
            .chain(mise_configs.iter().cloned())
            .chain(
                files
                    .iter()
                    .filter(|file| {
                        let name = file.rsplit('/').next().unwrap_or(file);
                        mise_env::CONFIGS.contains(&name)
                    })
                    .cloned(),
            )
            .collect();
    for config in &configs {
        mise_env::read(project_root, config, &mut loaded)?;
    }
    files.extend(loaded.files);
    derived.patterns.extend(loaded.patterns);
    derived.floating.extend(
        loaded
            .unplaced
            .into_iter()
            .map(crate::hashing::floating::FloatingPin::unhashable),
    );
    // A checkout that sets `submodules` brings their files in, and each submodule's pin fixes
    // them (its own submodules too): moving a pin runs the job.
    if steps
        .iter()
        .any(|step| crate::checkout_options::checks_out_submodules(step))
        || crate::checkout_options::job_checks_out_submodules(job)
        || walk.action_submodules
    {
        files.extend(derived.submodules.iter().cloned());
        // Where each submodule is fetched from, and whether it is (`update = none`): a new url
        // can fail the checkout at the same pins.
        if !derived.submodules.is_empty() {
            files.insert(".gitmodules".to_string());
        }
    }
    derived.config.sort();
    derived.files = files.into_iter().collect();
    Ok(derived)
}

/// Whether hashing `job_id` resolves an action's tag or branch (`uses: owner/repo@v1`, in its
/// steps or a local action's), or may resolve one that an action from another repository uses in
/// turn (#859), so a plan hands the job the commits it resolved. When cigen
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
        .and_then(|commands| {
            named::in_steps(config, job_id, job, &commands, project_root, submodules?)
        })
        .ok()
        .is_none_or(|(named, _)| !named.actions.is_empty() || !named.remote.is_empty())
}

#[cfg(test)]
mod tests;
