//! The path a generated file's header names its config by.

use anyhow::Result;
use std::path::{Component, Path, PathBuf};

/// What a generated file's header names the config by: its path from `output_dir`,
/// `/`-separated, through `..` when it's outside (`../app/.cigen`). Both are resolved through
/// symlinks first, so one directory reached two ways gives one name.
pub fn source(config_path: &Path, output_dir: &Path) -> Result<String> {
    let config = canonical(config_path)?;
    let output = canonical(output_dir)?;
    let common = config
        .components()
        .zip(output.components())
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<String> = output
        .components()
        .skip(common)
        .map(|_| "..".to_string())
        .collect();
    parts.extend(
        config
            .components()
            .skip(common)
            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
    );
    Ok(parts.join("/"))
}

/// `path` resolved through symlinks, as the OS resolves it: the longest part of it that exists
/// is canonicalized as given (so `ln/..` is the parent of where `ln` points, not the directory
/// holding `ln`), and the parts after it, which don't exist yet (an output directory `generate`
/// will create), follow with `.` and `..` resolved as text: no symlink can be among them.
fn canonical(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let parts: Vec<Component> = absolute.components().collect();
    for split in (1..=parts.len()).rev() {
        let existing: PathBuf = parts[..split].iter().collect();
        if let Ok(real) = existing.canonicalize() {
            let rest: PathBuf = parts[split..].iter().collect();
            return Ok(normalize(&real.join(rest)));
        }
    }
    Ok(normalize(&absolute))
}

/// `path` with `.` and `..` resolved without touching the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other),
        }
    }
    normal
}
