//! A generated file another config owns (#453): two configs that generate a workflow with the
//! same name into one directory would each overwrite the other's file, and the first config's
//! jobs would silently stop running. The existing file's `Source:` header says which config
//! wrote it.

use super::{Mark, is_file, mark};
use anyhow::{Context, Result};
use std::path::Path;

/// A file this config would write that another config's header claims.
#[derive(Debug, PartialEq)]
pub struct Claimed {
    /// The file, `/`-separated, from the output directory.
    pub path: String,
    /// The config that wrote it, by its path from the output directory, as its header names it.
    pub source: String,
}

/// The first of `rendered` (paths from `root`) whose file on disk is a workflow or CircleCI
/// config generated from a config other than `source` that's still there. A file without
/// cigen's header, or a symlink, isn't anyone's; nor is one whose config is gone (moved or
/// renamed), so regenerating from its new place takes the file back.
pub fn claimed(root: &Path, source: &str, rendered: &[&str]) -> Result<Option<Claimed>> {
    let source = source.trim_start_matches("./");
    for path in rendered {
        let full = root.join(path);
        if !is_file(&full) {
            continue;
        }
        let bytes = std::fs::read(&full).with_context(|| format!("reading {}", full.display()))?;
        if let Some(Mark::Config(other)) = mark(path, &String::from_utf8_lossy(&bytes))
            && other != source
            && root.join(&other).exists()
        {
            return Ok(Some(Claimed {
                path: (*path).to_string(),
                source: other,
            }));
        }
    }
    Ok(None)
}
