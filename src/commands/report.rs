//! Output shared by the commands: the `--format` choice, JSON printing, and the text form of
//! config errors.

use cigen::config::{ConfigError, ConfigErrors};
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

/// Prints a command's error to stderr. Config errors are printed one by one with their fix,
/// the same way for every command.
pub fn print_error(error: &anyhow::Error) {
    let errors = if let Some(errors) = error.downcast_ref::<ConfigErrors>() {
        errors.0.clone()
    } else if let Some(single) = error.downcast_ref::<ConfigError>() {
        vec![single.clone()]
    } else {
        eprintln!("Error: {error:#}");
        return;
    };
    for config_error in &errors {
        eprintln!("error: {config_error}");
    }
    let count = errors.len();
    let noun = if count == 1 { "problem" } else { "problems" };
    eprintln!(
        "\nThe config has {count} {noun}. `cigen validate --format json` lists them as data."
    );
}
