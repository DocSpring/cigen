//! Finding and loading a config. One schema, two layouts: a `cigen.yml` file, or the same
//! document split into files under `.cigen/` (see `layout`).

mod layout;
mod lower;
mod suggest;

use crate::schema::CigenConfig;
use anyhow::{Result, bail};
use std::path::{Path, PathBuf};

/// The config in `project_dir`: its `cigen.yml` or its `.cigen/` directory.
pub fn find(project_dir: &Path) -> Result<PathBuf> {
    let file = project_dir.join("cigen.yml");
    let dir = project_dir.join(".cigen");
    match (file.is_file(), dir.is_dir()) {
        (true, true) => bail!(
            "{} has both cigen.yml and .cigen/. They are two layouts of the same config: keep one.",
            display_dir(project_dir)
        ),
        (true, false) => Ok(file),
        (false, true) => Ok(dir),
        (false, false) => bail!(
            "No cigen config in {}: create cigen.yml or a .cigen/ directory.",
            display_dir(project_dir)
        ),
    }
}

/// Loads and checks the config at `path` (a `cigen.yml` file or a `.cigen/` directory).
pub fn load(path: &Path) -> Result<CigenConfig> {
    if !path.exists() {
        bail!("Config not found: {}", path.display());
    }
    if let Some(project_dir) = path.parent() {
        let name = path.file_name().and_then(|n| n.to_str());
        let other = match name {
            Some("cigen.yml") => Some(project_dir.join(".cigen")),
            Some(".cigen") => Some(project_dir.join("cigen.yml")),
            _ => None,
        };
        if let Some(other) = other
            && other.exists()
        {
            bail!(
                "{} has both cigen.yml and .cigen/. They are two layouts of the same config: keep one.",
                display_dir(project_dir)
            );
        }
    }
    let document = layout::read(path)?;
    lower::lower(&document)
}

/// Loads and checks a whole config from text, in the single-file (`cigen.yml`) layout.
pub fn from_str(text: &str) -> Result<CigenConfig> {
    lower::lower(&layout::parse(text, "cigen.yml")?)
}

fn display_dir(dir: &Path) -> String {
    if dir.as_os_str().is_empty() {
        ".".to_string()
    } else {
        dir.display().to_string()
    }
}
