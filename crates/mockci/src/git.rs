//! Git commands that only ever touch the repository they're pointed at.

use anyhow::{Context, Result, bail};
use std::path::Path;
use std::process::Command;

/// A `git` command with every inherited `GIT_*` variable removed. Inside a git hook, git
/// exports `GIT_DIR` and `GIT_INDEX_FILE`, which would point these commands at the repository
/// running the hook instead of the simulated one.
pub fn command() -> Command {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
}

/// Runs git in `cwd` and returns its standard output.
pub fn run(args: &[&str], cwd: &Path) -> Result<String> {
    let output = command()
        .args(args)
        .current_dir(cwd)
        .output()
        .context("running git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(String::from_utf8(output.stdout)?)
}
