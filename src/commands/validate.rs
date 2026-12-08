//! `cigen validate`: load the config and report every problem in it.

use super::generate::project_root;
use super::report::{OutputFormat, print_json};
use anyhow::{Context, Result};
use cigen::config::{ConfigErrors, find, load_for};
use cigen::planning::warnings::nothing_planned;
use clap::Args;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Args)]
pub struct ValidateArgs {
    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(short, long)]
    pub config: Option<PathBuf>,

    /// The project root, where input patterns, step paths and module files are looked up
    /// (default: the folder that holds the config, as for generate)
    #[arg(long = "base-dir")]
    pub base_dir: Option<PathBuf>,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

#[derive(Serialize)]
struct Report<'a> {
    valid: bool,
    config: Option<&'a Path>,
    errors: &'a ConfigErrors,
    /// Problems that don't stop it generating (`cigen generate` prints them too).
    warnings: &'a [cigen::report::Warning],
}

/// Returns whether the config is valid. Errors in text form go to stderr through the caller,
/// like every other command's config errors; JSON goes to stdout either way.
pub fn validate_command(args: ValidateArgs) -> Result<bool> {
    // validate predicts generate, so files are looked up in the project generate writes for: the
    // folder that holds the config. `--base-dir` overrides it, for a config kept outside the
    // repository it describes (#379), and then a relative `--config` is read inside it, as
    // `explain` and `hash` read theirs.
    let base_dir = args.base_dir.as_deref();
    let (path, config_path) = match args.config {
        Some(path) => {
            let resolved = base_dir.map_or_else(|| path.clone(), |dir| in_base_dir(dir, &path));
            (Ok(path), Some(resolved))
        }
        None => match find(base_dir.unwrap_or(Path::new("."))) {
            Ok(found) => (Ok(found.clone()), Some(found)),
            Err(error) => (Err(ConfigErrors::from(error)), None),
        },
    };
    let root = match (base_dir, &config_path) {
        (Some(dir), _) => dir.to_path_buf(),
        (None, Some(config)) => project_root(config),
        (None, None) => PathBuf::from("."),
    };
    let root = root.as_path();
    let result = path
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|path| {
            let config = config_path.as_deref().unwrap_or(path);
            load_for(config, root).map(|config| (path, config))
        })
        .and_then(|(path, config)| {
            let refused = cigen::orchestrator::after_checks::check_providers(&config, root);
            if refused.is_empty() {
                Ok((path, config))
            } else {
                Err(ConfigErrors(refused))
            }
        });
    let warnings = match &result {
        Ok((path, config)) => {
            let config_file = path
                .file_name()
                .and_then(|name| name.to_str())
                .with_context(|| format!("the config path has no file name: {}", path.display()))?;
            nothing_planned(config, config_file, root)?
                .into_iter()
                .map(|message| cigen::report::Warning {
                    code: cigen::planning::warnings::CODE.to_string(),
                    message,
                })
                .chain(
                    cigen::config::triggers::gate_warnings(config)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::triggers::WARNING_CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::hashing::excludes::warnings(config, root)?
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::hashing::excludes::CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::hashing::never_skips::warnings(config, root)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::hashing::never_skips::CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::modules::lockfile_note::warnings(config, root)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::modules::lockfile_note::CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::config::triggers::circleci_warnings(config)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::triggers::BASES_WARNING_CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::config::flags::warnings(config)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::flags::WARNING_CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    config
                        .unused_templates
                        .iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::templates::UNUSED_WARNING_CODE.to_string(),
                            message: message.clone(),
                        }),
                )
                .collect::<Vec<_>>()
        }
        Err(_) => Vec::new(),
    };
    let mut warnings = warnings;
    if base_dir.is_none()
        && let Some(config) = &config_path
        && let Some(hint) = base_dir_hint(config, root, &warnings)
    {
        warnings.push(hint);
    }
    let result = result.map(|(_, config)| (config.jobs.len(), config.workflows.len()));
    match args.format {
        OutputFormat::Json => {
            let none = ConfigErrors(Vec::new());
            print_json(&Report {
                valid: result.is_ok(),
                config: path.as_deref().ok(),
                errors: result.as_ref().err().unwrap_or(&none),
                warnings: &warnings,
            })?;
            Ok(result.is_ok())
        }
        OutputFormat::Text => {
            let (jobs, workflows) = result?;
            let path = path.expect("the config loaded, so it was found");
            println!(
                "{} is valid: {jobs} job(s) in {workflows} workflow(s).",
                path.display()
            );
            for warning in &warnings {
                eprintln!("warning: {}", warning.message);
            }
            Ok(true)
        }
    }
}

/// `path` as given when it's absolute or `base_dir` is the current directory (so messages name it
/// as the user wrote it), else inside `base_dir`.
fn in_base_dir(base_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() || base_dir == Path::new(".") {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    }
}

/// The hint for a config kept outside the current directory whose excludes, looked up in its
/// own folder, remove nothing: it may describe the repository here (#379), which `--base-dir .`
/// names.
fn base_dir_hint(
    config: &Path,
    root: &Path,
    warnings: &[cigen::report::Warning],
) -> Option<cigen::report::Warning> {
    let excludes = warnings
        .iter()
        .any(|warning| warning.code == cigen::hashing::excludes::CODE);
    let here = std::env::current_dir().ok()?;
    let project = std::fs::canonicalize(root).ok()?;
    (excludes && !project.starts_with(&here)).then(|| cigen::report::Warning {
        code: BASE_DIR_HINT.to_string(),
        message: format!(
            "the config is outside the current directory, so its files were looked up in `{}`, \
             the folder that holds it, where `generate` would write; if it describes the \
             repository here, run `cigen validate --config {} --base-dir .`",
            root.display(),
            config.display()
        ),
    })
}

/// The hint's code, stable for `--format json`.
const BASE_DIR_HINT: &str = "validate_base_dir";
