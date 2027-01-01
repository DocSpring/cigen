//! Finding and loading a config. One schema, two layouts: a `cigen.yml` file, or the same
//! document split into files under `.cigen/` (see `layout`).

pub mod after_all;
mod always_run;
mod artifacts;
mod artifacts_overlap;
pub mod built_images;
pub mod changed_from_main;
pub mod circleci_halt;
mod code;
mod command_calls;
pub mod command_inputs;
mod command_sections;
pub mod default_branch;
pub mod docker_restart;
mod error;
pub mod finished;
pub mod flag_needs;
pub mod flag_parameters;
pub mod flags;
pub mod gate_name;
pub mod github_job_condition;
mod github_keys;
mod inline_commands;
mod input_matches;
pub mod job_triggers;
mod label_env;
mod layout;
mod local_clone;
mod lower;
mod matrix_values;
mod modules;
mod narrow;
mod parse;
pub mod pipeline_contexts;
pub mod placements;
mod planner_runner;
mod runner_speedups;
mod services;
mod skip_false;
mod skip_mode;
mod split_matrix;
pub mod starlark;
pub(crate) mod suggest;
pub mod template_excludes;
pub mod templates;
pub mod triggers;
mod trust_inputs;
pub mod unmatched_inputs;
mod when_skipped;
mod workflow_runner;
mod working_directory;

pub use code::ErrorCode;
pub use error::{ConfigError, ConfigErrors};
pub use input_matches::warn_case_collisions;

use crate::schema::CigenConfig;
use std::path::{Path, PathBuf};

/// The config in `project_dir`: its `cigen.yml` or its `.cigen/` directory.
pub fn find(project_dir: &Path) -> Result<PathBuf, ConfigError> {
    // Found in the current directory, the path reads `.cigen`, not `./.cigen`.
    let within = |name: &str| {
        if project_dir == Path::new(".") {
            PathBuf::from(name)
        } else {
            project_dir.join(name)
        }
    };
    let file = within("cigen.yml");
    let dir = within(".cigen");
    match (file.is_file(), holds_split_config(&dir)) {
        (true, true) => Err(both_layouts(project_dir)),
        (true, false) => Ok(file),
        (false, true) => Ok(dir),
        (false, false) => Err(ConfigError::new(
            ErrorCode::ConfigNotFound,
            format!("no cigen config in {}", display_dir(project_dir)),
        )
        .suggest("Create cigen.yml or a .cigen/ directory, or pass `--config <path>`.")),
    }
}

/// Whether `dir` is a `.cigen/` config. Generated CI steps keep files in `.cigen/` too (`bin/`,
/// `cache/`, `skip-cache/`), so a `.cigen/` beside a `cigen.yml` is a second layout only when it
/// holds config files.
fn holds_split_config(dir: &Path) -> bool {
    dir.join("config.yml").is_file()
        || ["config", "commands", "templates", "workflows"]
            .iter()
            .any(|part| dir.join(part).is_dir())
}

/// Loads and checks the config at `path` (a `cigen.yml` file or a `.cigen/` directory), for the
/// project it's in: its modules are checked against the directory that holds it.
pub fn load(path: &Path) -> Result<CigenConfig, ConfigErrors> {
    load_for(path, own_project(path))
}

/// The project a config is in: the directory that holds the `cigen.yml` or `.cigen/`.
fn own_project(path: &Path) -> &Path {
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    }
}

/// Loads and checks the config at `path` for the project at `project_dir`, which needn't hold
/// it (`--config ../cigen.yml`): modules are checked against `project_dir`, where they run.
pub fn load_for(path: &Path, project_dir: &Path) -> Result<CigenConfig, ConfigErrors> {
    let document = crate::timings::time("load.read", || read(path))?;
    check(&document, project_dir, true, true)
}

/// [`load_for`] without reading every job's steps for what cigen refuses
/// (`inputs::trust::report`): its errors and warnings never change the generated files, so
/// `generate --check --fast` leaves them to `validate` (#950).
pub fn load_for_fast_check(path: &Path, project_dir: &Path) -> Result<CigenConfig, ConfigErrors> {
    let document = read(path)?;
    check(&document, project_dir, true, false)
}

/// `errors` found after loading the config at `path` (on the expanded config, `orchestrator::
/// after_checks`), each in the file that defines the key it's at, as loading's own errors are.
pub fn located(path: &Path, errors: ConfigErrors) -> ConfigErrors {
    match read(path) {
        Ok(document) => ConfigErrors(
            errors
                .0
                .into_iter()
                // An error at no key (a provider's) belongs to no one file.
                .map(|error| {
                    if error.path.is_empty() {
                        error
                    } else {
                        lower::locate(error, &document)
                    }
                })
                .collect(),
        ),
        Err(_) => errors,
    }
}

/// Where a `.star` file built a job, and what the `.star` files read from the project.
pub struct BuiltBy {
    /// The `.star` file that registered the job
    pub file: PathBuf,
    /// The line of its `cigen.*` call, 1-based
    pub line: usize,
    /// The project files `repo.read` read and `repo.exists` looked for, and the patterns
    /// `repo.glob` listed, sorted: the evaluation looks at them for every job at once, so a change
    /// to any of them can change this one
    pub reads: Vec<String>,
}

/// The `.star` call that built `workflow`'s `job`, or `None` when YAML defines it.
pub fn built_by(path: &Path, workflow: &str, job: &str) -> Option<BuiltBy> {
    let document = read(path).ok()?;
    let key = ["workflows", workflow, "jobs", job];
    let line = document.line(&key)?;
    let reads = &document.star_reads;
    let mut read: Vec<String> = reads
        .files
        .keys()
        .chain(reads.exists.keys())
        .chain(reads.globs.keys())
        .cloned()
        .collect();
    read.sort();
    read.dedup();
    Some(BuiltBy {
        file: document.source(&key).to_path_buf(),
        line,
        reads: read,
    })
}

/// [`load_for`] for `cigen hash`, which checks the inputs of each job it hashes as it lists them,
/// so loading doesn't check every job's (#301: on a large project that doubled a hash's time).
pub fn load_for_hashing(path: &Path, project_dir: &Path) -> Result<CigenConfig, ConfigErrors> {
    let document = read(path)?;
    check(&document, project_dir, false, false)
}

/// Lowers the document and runs every job's modules through the registry and the project.
fn check(
    document: &layout::Document,
    project_dir: &Path,
    inputs: bool,
    refusals: bool,
) -> Result<CigenConfig, ConfigErrors> {
    let mut config = crate::timings::time("load.lower", || lower::lower(document))?;
    let whole = split_matrix::split(&mut config);
    split_matrix::keep_whole_where_refused(&mut config, whole, project_dir);
    // Loading for a hash (`inputs` false) leaves a file git can't give to the hash.
    let checked = crate::timings::time("load.modules", || {
        modules::check(&config, document, project_dir, !inputs)
    });
    let mut errors = crate::timings::time("load.services", || {
        services::check(&config, document, &checked)
    });
    errors.splice(0..0, checked.errors);
    if inputs {
        errors.extend(crate::timings::time("load.input_matches", || {
            input_matches::check(&config, project_dir)
        }));
    }
    // Every step and key cigen refuses, once the rest of the config holds: under
    // `strict_inputs`, one no `trust_inputs` covers is an error (`inputs::trust`).
    if refusals && errors.is_empty() {
        // Every path question shares one listing of the tree, under a command's own snapshot
        // or this one (`generate` and `explain` take none of their own).
        let _snapshot = crate::pathspec::Snapshot::begin();
        let report = crate::timings::time("load.trust_report", || {
            crate::inputs::trust::report::check(&config, project_dir)
        });
        errors.extend(report.errors.into_iter().map(|error| {
            let path: Vec<&str> = error.path.iter().map(String::as_str).collect();
            let file = document.source(&path).to_path_buf();
            error.in_file(&file)
        }));
        config.input_warnings = report.warnings;
    }
    if errors.is_empty() {
        Ok(config)
    } else {
        Err(ConfigErrors(errors))
    }
}

/// Reads either layout into one document, refusing a project that has both.
fn read(path: &Path) -> Result<layout::Document, ConfigErrors> {
    if !path.exists() {
        return Err(
            ConfigError::new(ErrorCode::ConfigNotFound, "config not found")
                .in_file(path)
                .suggest("Pass the path of a cigen.yml file or a .cigen/ directory.")
                .into(),
        );
    }
    if let Some(project_dir) = path.parent() {
        let name = path.file_name().and_then(|n| n.to_str());
        let other = match name {
            Some("cigen.yml") => {
                Some(project_dir.join(".cigen")).filter(|dir| holds_split_config(dir))
            }
            Some(".cigen") => Some(project_dir.join("cigen.yml")),
            _ => None,
        };
        if let Some(other) = other
            && other.exists()
        {
            return Err(both_layouts(project_dir).into());
        }
    }
    Ok(layout::read(path)?)
}

/// The config at `path` as one `cigen.yml` document: a `.cigen/` directory's files merged the
/// way the loader merges them. The config is checked first, so the document always loads.
pub fn expand(path: &Path) -> Result<serde_yaml::Mapping, ConfigErrors> {
    let document = read(path)?;
    check(&document, own_project(path), true, true)?;
    Ok(document.root)
}

/// Loads and checks a whole config from text, in the single-file (`cigen.yml`) layout.
pub fn from_str(text: &str) -> Result<CigenConfig, ConfigErrors> {
    lower::lower(&layout::parse(text, "cigen.yml")?)
}

fn both_layouts(project_dir: &Path) -> ConfigError {
    ConfigError::new(
        ErrorCode::BothLayouts,
        format!(
            "{} has both cigen.yml and .cigen/",
            display_dir(project_dir)
        ),
    )
    .suggest("They are two layouts of the same config: keep one.")
}

fn display_dir(dir: &Path) -> String {
    if dir.as_os_str().is_empty() {
        ".".to_string()
    } else {
        dir.display().to_string()
    }
}
