//! The job lists `cigen flags` writes for `cigen plan --flags-dir`: `off` (the jobs waiting for a
//! flag that isn't set) and `gated` (every job waiting for a flag), one name a line, ending with
//! [`END`]. The plan refuses a list it can't read whole: missing, not a file, not UTF-8, or
//! without the end line (empty or cut short), so a broken flags directory never runs a gated job.

use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::path::Path;

/// The last line of every list: a list without it was cut short.
pub const END: &str = "# end";

/// Writes `<dir>/<name>`, one job name a line, then [`END`].
pub fn write(dir: &Path, name: &str, jobs: &BTreeSet<String>) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut text: String = jobs.iter().map(|job| format!("{job}\n")).collect();
    text.push_str(END);
    text.push('\n');
    let path = dir.join(name);
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

/// Reads `<dir>/<name>` as [`write`] wrote it.
pub fn read(dir: &Path, name: &str) -> Result<BTreeSet<String>> {
    let path = dir.join(name);
    if !path.is_file() {
        bail!(
            "{} isn't a file: `cigen flags --out {}` writes it",
            path.display(),
            dir.display()
        );
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("reading {} (it must be UTF-8 text)", path.display()))?;
    let mut lines: Vec<&str> = text.lines().map(str::trim).collect();
    if lines.last() != Some(&END) {
        bail!(
            "{} doesn't end with `{END}`, so it's empty or cut short",
            path.display()
        );
    }
    lines.pop();
    Ok(lines
        .into_iter()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}
