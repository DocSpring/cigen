//! `cigen unclaimed`: the tracked files no job's hash reads (`cigen::unclaimed`).

use super::hash::{canonicalize_path, resolve_path};
use super::report::{OutputFormat, print_json};
use anyhow::Result;
use cigen::unclaimed::{Unclaimed, unclaimed};
use clap::Args;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct UnclaimedArgs {
    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(short, long)]
    pub config: Option<PathBuf>,

    /// The project root, whose tracked files are listed
    #[arg(long = "base-dir", default_value = ".")]
    pub base_dir: PathBuf,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Exit 1 when any file is unclaimed, so CI can require every file to be claimed
    #[arg(long)]
    pub check: bool,
}

/// Lists the unclaimed files. `Ok(false)` means `--check` found some.
pub fn unclaimed_command(args: UnclaimedArgs) -> Result<bool> {
    // One listing of the tree for every path question (#626): it only reads.
    let _snapshot = cigen::pathspec::Snapshot::begin();
    let root = canonicalize_path(&args.base_dir)?;
    let config_path = match &args.config {
        Some(path) => resolve_path(&root, path),
        None => cigen::config::find(&args.base_dir)?,
    };
    let config = cigen::config::load_for(&config_path, &root)?;
    let found = unclaimed(&config, &config_path, &root)?;
    match args.format {
        OutputFormat::Json => print_json(&found)?,
        OutputFormat::Text => print!("{}", render(&found)),
    }
    Ok(!(args.check && !found.files.is_empty()))
}

fn render(found: &Unclaimed) -> String {
    let mut out = String::new();
    let counts = format!(
        "{} read by a job's hash, {} in the config, {} under `unclaimed`",
        found.claimed, found.config, found.ignored
    );
    if found.files.is_empty() {
        out.push_str(&format!(
            "Every tracked file is claimed ({} files: {counts}).\n",
            found.tracked
        ));
    } else {
        let noun = if found.files.len() == 1 {
            "file is"
        } else {
            "files are"
        };
        out.push_str(&format!(
            "{} of {} tracked {noun} unclaimed: no job's hash reads them ({counts}).\n",
            found.files.len(),
            found.tracked
        ));
        for file in &found.files {
            out.push_str(&format!("  {file}\n"));
        }
        out.push_str(
            "\nAdd each file a job uses to its `inputs`, and list the rest under `unclaimed`.\n",
        );
    }
    for pattern in &found.unused_patterns {
        out.push_str(&format!(
            "\nThe `unclaimed` glob `{pattern}` matches no tracked file: remove it if it's stale.\n"
        ));
    }
    out
}
