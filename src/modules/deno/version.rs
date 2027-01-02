//! Which Deno a job uses: `version:`, else the nearest pin in `path` or a folder above it. In
//! each folder `.dvmrc` comes first, then the `deno` line of `.tool-versions` (asdf's and mise's
//! file); a `.tool-versions` without one is passed over. With no pin, loading fails: cigen
//! doesn't pick a Deno for the project (setup-deno's own default, `2.x`, isn't written anywhere
//! a change to it would show).
//!
//! The module hands setup-deno the version itself (`deno-version`), never the file, so the rules
//! here are the only ones: a `.dvmrc` is one version and nothing else, as setup-deno reads it
//! (the whole file, trimmed), and a `deno` line names one version with nothing after it, as
//! setup-deno's pattern for the line (`^deno\s+v?(\S+)$`) does.
use crate::hashing::floating::check_deno_version;
use crate::modules::{in_path, paths};
use anyhow::{Result, bail};
use std::path::Path;

/// Where Deno's version comes from, and the version as written.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Version {
    /// `version:`, or the file it was read from (`` `.dvmrc` ``).
    pub source: String,
    pub spec: String,
}

/// The Deno version for the project in `path`.
pub(super) fn deno(root: &Path, path: &str, given: Option<&str>) -> Result<Version> {
    let version = match given {
        Some(spec) => Version {
            source: "`version:`".to_string(),
            spec: spec.trim().to_string(),
        },
        None => match pinned(root, path)? {
            Some(version) => version,
            None => bail!(
                "the deno module needs a Deno version: set `version:` (such as `2.1.4` or `2.x`), or commit a `.dvmrc` in `{path}` or a folder above it, or a `deno` line in `.tool-versions` there"
            ),
        },
    };
    if let Err(error) = check_deno_version(&version.spec) {
        bail!("{}: {error:#}", version.source);
    }
    Ok(version)
}

/// The nearest `.dvmrc`, or `.tool-versions` with a `deno` line, in `path` or a folder above it.
fn pinned(root: &Path, path: &str) -> Result<Option<Version>> {
    for dir in paths::dirs_up(path) {
        let file = in_path(&dir, ".dvmrc");
        if let Some(text) = crate::tree::read_to_string(root, Path::new(&file))? {
            return dvmrc(&file, &text).map(Some);
        }
        let file = in_path(&dir, ".tool-versions");
        if let Some(text) = crate::tree::read_to_string(root, Path::new(&file))?
            && let Some(version) = tool_versions(&file, &text)?
        {
            return Ok(Some(version));
        }
    }
    Ok(None)
}

fn dvmrc(file: &str, text: &str) -> Result<Version> {
    let spec = text.trim();
    if spec.is_empty() {
        bail!("`{file}` is empty; write a Deno version in it, such as `2.1.4`");
    }
    if spec.split_whitespace().count() > 1 {
        bail!(
            "`{file}` holds more than a version; setup-deno reads the whole file as the version, so write only one, such as `2.1.4`"
        );
    }
    Ok(Version {
        source: format!("`{file}`"),
        spec: spec.to_string(),
    })
}

/// The version on the `deno` line of a `.tool-versions`, if it has one.
fn tool_versions(file: &str, text: &str) -> Result<Option<Version>> {
    let mut found = None;
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() != Some("deno") {
            continue;
        }
        let rest: Vec<&str> = words.collect();
        let [spec] = rest.as_slice() else {
            bail!(
                "`{file}` says `{}`; setup-deno reads a `deno` line only when it names one version and nothing after it (no fallbacks or comment), so write it as `deno 2.1.4`",
                line.trim()
            );
        };
        if found.is_some() {
            bail!("`{file}` has two `deno` lines; keep one");
        }
        found = Some(Version {
            source: format!("`{file}`"),
            spec: spec.to_string(),
        });
    }
    Ok(found)
}
