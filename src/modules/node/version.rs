//! Where the node module's Node version comes from: `version:`, a version file (`.nvmrc`,
//! `.node-version`) in `path` or at the root, or `engines.node`.
use crate::modules::in_path;
use anyhow::{Result, bail};
use std::path::Path;

const VERSION_FILES: &[&str] = &[".nvmrc", ".node-version"];

/// Where Node's version comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Version {
    /// A version file, relative to the project root, and the version it holds.
    File {
        file: String,
        version: String,
    },
    Given(String),
    /// `engines.node` in a `package.json` (relative to the project root): a range.
    Engines {
        file: String,
        range: String,
    },
    /// The Node the image or runner already has.
    Preinstalled,
}

impl Version {
    /// The version as written, unless it's the image's or runner's own.
    pub fn spec(&self) -> Option<&str> {
        match self {
            Version::File { version, .. }
            | Version::Given(version)
            | Version::Engines { range: version, .. } => Some(version),
            Version::Preinstalled => None,
        }
    }

    /// The version for a package in `path`, given `version:` as `given`.
    pub fn find(root: &Path, path: &str, given: Option<&str>, package_json: &str) -> Result<Self> {
        let version = match given {
            Some("preinstalled") => Version::Preinstalled,
            Some(version) => {
                if let Some(file) = version_file(path, root)? {
                    bail!("`version: {version}` and `{file}` both pin Node; remove one");
                }
                Version::Given(version.to_string())
            }
            None => match version_file(path, root)? {
                Some(file) => {
                    let version = std::fs::read_to_string(root.join(&file))?
                        .trim()
                        .to_string();
                    if version.is_empty() {
                        bail!("`{file}` is empty; write a Node version in it");
                    }
                    Version::File { file, version }
                }
                None => match engines(root, package_json)? {
                    Some(range) => Version::Engines {
                        file: package_json.to_string(),
                        range,
                    },
                    None => bail!(
                        "nothing pins Node's version: add `.nvmrc` (such as `22`), set `engines.node` in `{package_json}`, or set `version:` (a version, or `preinstalled` for the image's Node)"
                    ),
                },
            },
        };
        Ok(version)
    }
}

/// `engines.node` in `package_json`, if it's set.
fn engines(root: &Path, package_json: &str) -> Result<Option<String>> {
    let text = std::fs::read_to_string(root.join(package_json))?;
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| anyhow::anyhow!("`{package_json}` isn't valid JSON: {error}"))?;
    match json.pointer("/engines/node") {
        None => Ok(None),
        Some(serde_json::Value::String(range)) if !range.trim().is_empty() => {
            Ok(Some(range.trim().to_string()))
        }
        Some(other) => {
            bail!("`engines.node` in `{package_json}` is `{other}`; make it a version string")
        }
    }
}

/// The version file in `path`, else at the root. Two in one directory are an error.
fn version_file(path: &str, root: &Path) -> Result<Option<String>> {
    let mut dirs = vec![path.to_string()];
    if path != "." {
        dirs.push(".".to_string());
    }
    for dir in dirs {
        let found: Vec<String> = VERSION_FILES
            .iter()
            .map(|file| in_path(&dir, file))
            .filter(|file| root.join(file).is_file())
            .collect();
        match found.as_slice() {
            [] => continue,
            [file] => return Ok(Some(file.clone())),
            _ => bail!("`{}` and `{}` both pin Node; keep one", found[0], found[1]),
        }
    }
    Ok(None)
}
