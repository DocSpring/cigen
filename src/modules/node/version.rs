//! Where the node module's Node version comes from: `version:`, a version file (`.nvmrc`,
//! `.node-version`) in `path` or at the root, or `engines.node`.
use crate::modules::in_path;
use anyhow::{Result, bail};
use std::path::Path;

const VERSION_FILES: &[&str] = &[".nvmrc", ".node-version"];

/// Where Node's version comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum Version {
    /// A version file, relative to the project root, and the version it holds. `also` are the
    /// other version files beside it that name the same version (#368: projects keep `.nvmrc`
    /// for nvm and `.node-version` for fnm or volta): hashed too, never read by setup-node.
    File {
        file: String,
        version: String,
        also: Vec<String>,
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
                if let Some(files) = version_files(path, root)? {
                    bail!(
                        "`version: {version}` and `{}` both pin Node; remove one",
                        files[0]
                    );
                }
                Version::Given(version.to_string())
            }
            None => match version_files(path, root)? {
                Some(files) => agreed(root, files)?,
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
    let text = crate::tree::read_file(root, Path::new(package_json))?;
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

/// The version files in `path`, else at the root, in [`VERSION_FILES`] order.
fn version_files(path: &str, root: &Path) -> Result<Option<Vec<String>>> {
    let mut dirs = vec![path.to_string()];
    if path != "." {
        dirs.push(".".to_string());
    }
    for dir in dirs {
        let mut found = Vec::new();
        for file in VERSION_FILES.iter().map(|file| in_path(&dir, file)) {
            if crate::tree::is_file(root, Path::new(&file))? {
                found.push(file);
            }
        }
        if !found.is_empty() {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// The version `files` name, which must agree: setup-node reads the first, and the others are
/// hashed with it. A leading `v` doesn't count (`v22` and `22` are the same to nvm and fnm).
fn agreed(root: &Path, files: Vec<String>) -> Result<Version> {
    let mut read = Vec::new();
    for file in &files {
        let version = crate::tree::read_file(root, Path::new(file))?
            .trim()
            .to_string();
        if version.is_empty() {
            bail!("`{file}` is empty; write a Node version in it");
        }
        read.push(version);
    }
    let bare = |version: &str| version.strip_prefix('v').unwrap_or(version).to_string();
    for (file, version) in files.iter().zip(&read).skip(1) {
        if bare(version) != bare(&read[0]) {
            bail!(
                "`{}` pins Node `{}` but `{file}` pins `{version}`; setup-node reads `{}`, so change `{file}` to `{}` (or delete it)",
                files[0],
                read[0],
                files[0],
                read[0]
            );
        }
    }
    let mut files = files.into_iter();
    let file = files.next().expect("version_files finds at least one");
    Ok(Version::File {
        file,
        version: read.swap_remove(0),
        also: files.collect(),
    })
}
