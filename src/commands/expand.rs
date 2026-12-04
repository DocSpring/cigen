//! `cigen expand`: the whole config as one `cigen.yml` document.

use super::report::print_json;
use anyhow::{Context, Result};
use clap::{Args, ValueEnum};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DocumentFormat {
    Yaml,
    Json,
}

#[derive(Debug, Args)]
pub struct ExpandArgs {
    /// The config: a cigen.yml file or a .cigen/ directory (found in the current directory by default)
    #[arg(short, long)]
    pub config: Option<PathBuf>,

    /// Output format. YAML output is a cigen.yml that loads to the same config (comments aren't kept).
    #[arg(long, value_enum, default_value_t = DocumentFormat::Yaml)]
    pub format: DocumentFormat,
}

pub fn expand_command(args: ExpandArgs) -> Result<()> {
    let path = match args.config {
        Some(path) => path,
        None => cigen::config::find(Path::new("."))?,
    };
    let document = serde_yaml::Value::Mapping(cigen::config::expand(&path)?);
    match args.format {
        DocumentFormat::Yaml => {
            print!("{}", serde_yaml::to_string(&document)?);
            Ok(())
        }
        DocumentFormat::Json => {
            let json = serde_json::to_value(&document)
                .context("the config has a value JSON can't represent; use --format yaml")?;
            print_json(&json)
        }
    }
}
