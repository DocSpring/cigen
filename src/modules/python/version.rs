//! Which Python, uv and package manager a job uses.
//!
//! - Python: `version:`, else `.python-version` in `path` or the nearest folder above it (its
//!   first line, as pyenv and uv read it), else `requires-python` in `path`'s `pyproject.toml`.
//! - uv: `uv_version:`, else `required-version` in the nearest `uv.toml` or `pyproject.toml`
//!   `[tool.uv]` in `path` or a folder above it (as uv finds its settings), else `latest`.
//! - The package manager: `package_manager:`, else uv with a `uv.lock` in `path`, else pip with a
//!   `requirements.txt`.
//!
//! Each version may be loose (`3.12`, `>=3.12`, `0.13.x`): the hash resolves it to the newest
//! release it takes in (`crate::hashing::floating`), so a new release reruns the job.
use crate::hashing::floating::{PYTHON, UV, check_python_version};
use crate::modules::{in_path, paths};
use anyhow::{Result, bail};
use std::path::Path;

/// Where Python's version comes from, and the version as written.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Version {
    /// `version:`, or the file it was read from, relative to the project root.
    pub source: String,
    pub spec: String,
    /// The file it was read from, relative to the project root, which setup-python can read
    /// itself (`.python-version`, or `pyproject.toml` for `requires-python`).
    pub file: Option<String>,
}

/// The Python version for the module in `path`.
pub(super) fn python(root: &Path, path: &str, given: Option<&str>) -> Result<Version> {
    let version = match given {
        Some(spec) => Version {
            source: "`version:`".to_string(),
            spec: spec.trim().to_string(),
            file: None,
        },
        None => match version_file(root, path)? {
            Some(version) => version,
            None => match requires_python(root, path)? {
                Some(version) => version,
                None => bail!(
                    "nothing pins Python's version: add `.python-version` (such as `3.12`), set `requires-python` in `{}`, or set `version:`",
                    in_path(path, "pyproject.toml")
                ),
            },
        },
    };
    if let Err(error) = check_python_version(PYTHON, &version.spec) {
        bail!("{}: {error:#}", version.source);
    }
    Ok(version)
}

/// The first line of `.python-version` in `path`, else the nearest folder above it.
fn version_file(root: &Path, path: &str) -> Result<Option<Version>> {
    for dir in paths::dirs_up(path) {
        let file = in_path(&dir, ".python-version");
        let Some(text) = crate::tree::read_to_string(root, Path::new(&file))? else {
            continue;
        };
        let spec = text
            .lines()
            .map(|line| line.split('#').next().unwrap_or("").trim())
            .find(|line| !line.is_empty());
        let Some(spec) = spec else {
            bail!("`{file}` is empty; write a Python version in it, such as `3.12`");
        };
        return Ok(Some(Version {
            source: format!("`{file}`"),
            spec: spec.to_string(),
            file: Some(file),
        }));
    }
    Ok(None)
}

/// `[project] requires-python` in `path`'s `pyproject.toml`.
fn requires_python(root: &Path, path: &str) -> Result<Option<Version>> {
    let file = in_path(path, "pyproject.toml");
    let Some(table) = read_toml(root, &file)? else {
        return Ok(None);
    };
    let spec = table
        .get("project")
        .and_then(|project| project.get("requires-python"))
        .and_then(toml::Value::as_str);
    Ok(spec.map(|spec| Version {
        source: format!("`requires-python` in `{file}`"),
        spec: spec.trim().to_string(),
        file: Some(file.clone()),
    }))
}

/// The uv version for the module in `path`: `uv_version:`, else `required-version`, else
/// `latest`.
pub(super) fn uv(root: &Path, path: &str, given: Option<&str>) -> Result<Version> {
    let version = match given {
        Some(spec) => Version {
            source: "`uv_version:`".to_string(),
            spec: spec.trim().to_string(),
            file: None,
        },
        None => required_uv(root, path)?.unwrap_or_else(|| Version {
            source: "uv's default".to_string(),
            spec: "latest".to_string(),
            file: None,
        }),
    };
    if let Err(error) = check_python_version(UV, &version.spec) {
        bail!("{}: {error:#}", version.source);
    }
    Ok(version)
}

/// `required-version` in uv's settings, found as uv finds them: in `path` or the nearest folder
/// above it that has a `uv.toml` or a `pyproject.toml` with a `[tool.uv]` table (a `uv.toml`
/// wins in its folder).
fn required_uv(root: &Path, path: &str) -> Result<Option<Version>> {
    let required = |table: &toml::Table, file: &str| {
        table
            .get("required-version")
            .and_then(toml::Value::as_str)
            .map(|spec| Version {
                source: format!("`required-version` in `{file}`"),
                spec: spec.trim().to_string(),
                file: None,
            })
    };
    for dir in paths::dirs_up(path) {
        let uv_toml = in_path(&dir, "uv.toml");
        if let Some(table) = read_toml(root, &uv_toml)? {
            return Ok(required(&table, &uv_toml));
        }
        let pyproject = in_path(&dir, "pyproject.toml");
        if let Some(table) = read_toml(root, &pyproject)?
            && let Some(uv) = table
                .get("tool")
                .and_then(|tool| tool.get("uv"))
                .and_then(toml::Value::as_table)
        {
            return Ok(required(uv, &pyproject));
        }
    }
    Ok(None)
}

fn read_toml(root: &Path, file: &str) -> Result<Option<toml::Table>> {
    let Some(text) = crate::tree::read_to_string(root, Path::new(file))? else {
        return Ok(None);
    };
    match text.parse::<toml::Table>() {
        Ok(table) => Ok(Some(table)),
        Err(error) => bail!("`{file}` isn't valid TOML ({})", error.message()),
    }
}

/// The package manager that installs the job's dependencies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Manager {
    Uv,
    Pip,
}

impl Manager {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Uv => "uv",
            Self::Pip => "pip",
        }
    }
}

/// `package_manager:`, else uv with a `uv.lock` in `path`, else pip with a `requirements.txt`. A
/// job that installs nothing (`install: false`) needs neither file: it gets pip, which
/// setup-python ships, and the module only installs Python.
pub(super) fn manager(
    root: &Path,
    path: &str,
    given: Option<&str>,
    install: bool,
) -> Result<Manager> {
    match given {
        Some("uv") => return Ok(Manager::Uv),
        Some("pip") => return Ok(Manager::Pip),
        Some(other) => bail!("`package_manager: {other}` isn't one cigen knows; use `uv` or `pip`"),
        None => {}
    }
    if crate::tree::is_file(root, Path::new(&in_path(path, "uv.lock")))? {
        return Ok(Manager::Uv);
    }
    if crate::tree::is_file(root, Path::new(&in_path(path, "requirements.txt")))? {
        return Ok(Manager::Pip);
    }
    match crate::modules::in_unchecked_submodule(root, path) {
        Some(error) => Err(error),
        None if !install => Ok(Manager::Pip),
        None => bail!(
            "there's no `uv.lock` or `requirements.txt` in `{path}`, so cigen can't tell what installs the dependencies; commit one, set `path:` to the directory that has it, set `package_manager: pip` with `requirements:` naming your files, or set `install: false`"
        ),
    }
}
