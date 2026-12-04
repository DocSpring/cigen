//! `cigen validate`: load the config and report every problem in it.

use super::report::{OutputFormat, print_json};
use anyhow::Result;
use cigen::config::{ConfigErrors, find, load};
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
        .and_then(|path| load(path).map(|config| (config.jobs.len(), config.workflows.len())));
    match args.format {
        OutputFormat::Json => {
            let none = ConfigErrors(Vec::new());
            print_json(&Report {
                valid: result.is_ok(),
                config: path.as_deref().ok(),
                errors: result.as_ref().err().unwrap_or(&none),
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
            Ok(true)
        }
    }
}
