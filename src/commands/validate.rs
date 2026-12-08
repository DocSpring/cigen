//! `cigen validate`: load the config and report every problem in it.

use super::generate::project_root;
use super::report::{OutputFormat, print_json};
use anyhow::{Context, Result};
use cigen::config::{ConfigErrors, find, load};
use cigen::planning::warnings::nothing_planned;
use clap::Args;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Args)]
pub struct ValidateArgs {
    /// The config: a cigen.yml file or a .cigen/ directory (found in the current directory by default)
    #[arg(short, long)]
    pub config: Option<PathBuf>,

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
    let path = match args.config {
        Some(path) => Ok(path),
        None => find(Path::new(".")).map_err(ConfigErrors::from),
    };
    let result = path
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|path| load(path).map(|config| (path, config)))
        .and_then(|(path, config)| {
            let refused =
                cigen::orchestrator::after_checks::check_providers(&config, &project_root(path));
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
            nothing_planned(config, config_file, &project_root(path))?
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
                    cigen::hashing::excludes::warnings(config, &project_root(path))?
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::hashing::excludes::CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::hashing::never_skips::warnings(config, &project_root(path))
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::hashing::never_skips::CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::modules::lockfile_note::warnings(config, &project_root(path))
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
                .collect()
        }
        Err(_) => Vec::new(),
    };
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
