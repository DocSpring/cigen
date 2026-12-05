//! Output shared by the commands: the `--format` choice, JSON printing, and the text form of
//! config errors.

use cigen::config::{ConfigError, ConfigErrors, ErrorCode};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

pub fn print_json(value: &impl Serialize) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

/// A command's error as config errors: the config's own, or any other failure as one error
/// with the code `error`. None for a failure that isn't the config's, kept as text.
fn config_errors(error: &anyhow::Error) -> Option<Vec<ConfigError>> {
    if let Some(errors) = error.downcast_ref::<ConfigErrors>() {
        Some(errors.0.clone())
    } else {
        error
            .downcast_ref::<ConfigError>()
            .map(|single| vec![single.clone()])
    }
}

/// Prints a command's error. As JSON, `{"errors": [...]}` on stdout, every error with its code;
/// as text, on stderr, config errors one by one with their fix, the same way for every command.
pub fn print_error(error: &anyhow::Error, format: OutputFormat) {
    let errors = config_errors(error);
    if format == OutputFormat::Json {
        let errors = errors
            .unwrap_or_else(|| vec![ConfigError::new(ErrorCode::Error, format!("{error:#}"))]);
        #[derive(Serialize)]
        struct Failure {
            errors: Vec<ConfigError>,
        }
        match serde_json::to_string_pretty(&Failure { errors }) {
            Ok(json) => println!("{json}"),
            Err(_) => eprintln!("Error: {error:#}"),
        }
        return;
    }
    let Some(errors) = errors else {
        eprintln!("Error: {error:#}");
        return;
    };
    for config_error in &errors {
        eprintln!("error: {config_error}");
    }
    let count = errors.len();
    let noun = if count == 1 { "problem" } else { "problems" };
    // `cigen validate` doesn't generate, so it never sees what only generating finds.
    let command = if errors
        .iter()
        .any(|error| error.code == ErrorCode::WorkflowTooLarge)
    {
        "generate"
    } else {
        "validate"
    };
    eprintln!(
        "\nThe config has {count} {noun}. `cigen {command} --format json` lists them as data."
    );
}
