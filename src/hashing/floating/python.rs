//! Loose Python and uv versions (`3.12`, `>=3.12`, `0.13.x`, `latest`), each resolved to the
//! newest stable release it takes in: Python's from the manifest `actions/setup-python` installs
//! from, uv's from Astral's release list, which `astral-sh/setup-uv` reads. An exact release
//! (`3.12.8`) resolves to itself.
//!
//! Python's version may also name (#783):
//! - a version with no stable release yet (`3.15`): the newest prerelease it takes in, as
//!   setup-python's `allow-prereleases` installs, under the manifest's name (`3.15.0-alpha.5`);
//! - a free-threaded build (`3.14t`, from 3.13 on): the release its base version resolves to,
//!   with the `t` (`3.14.2t`), which setup-python installs from the same manifest;
//! - PyPy (`pypy3.11`), resolved from PyPy's own release list (`pypy`).
//!
//! Replay doesn't resolve them (`Source::AsOf` hashes them by name, as `--no-resolve` does):
//! Python's manifest has no release dates.

use super::pypy;
use super::pyspec::{self, PySpec};
use super::{Resolution, Source, TIMEOUT, fetch, fixed, unresolved};
use anyhow::{Context, Result, bail};
use pep440_rs::Version;
use std::sync::OnceLock;

/// The `toolchain` of a Python version's pin.
pub const PYTHON: &str = "python";
/// The `toolchain` of a uv version's pin.
pub const UV: &str = "uv";

/// One of the two tools, and where its releases are listed.
struct Tool {
    name: &'static str,
    /// The variable that points cigen elsewhere (a `file://` directory in tests).
    var: &'static str,
    url: &'static str,
    file: &'static str,
    /// Whether the word `latest` is a version.
    latest: bool,
    parse: fn(&str) -> Result<Vec<Release>>,
}

/// A release in a tool's list: its version, and its name there, which setup-python installs by
/// (`3.15.0-alpha.5`, where the version reads `3.15.0a5`).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Release {
    version: Version,
    name: String,
}

impl Release {
    fn stable(name: &str) -> Option<Self> {
        pyspec::stable(name).map(|version| Self {
            version,
            name: name.trim().trim_start_matches('v').to_string(),
        })
    }
}

/// What a Python version names.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Flavor<'a> {
    CPython(&'a str),
    /// The base version of a free-threaded build: `3.14` for `3.14t`.
    FreeThreaded(&'a str),
    /// What follows `pypy`: `3.11` for `pypy3.11`.
    PyPy(&'a str),
}

fn flavor(spec: &str) -> Flavor<'_> {
    let spec = spec.trim();
    if let Some(rest) = spec.strip_prefix("pypy") {
        return Flavor::PyPy(rest.strip_prefix('-').unwrap_or(rest));
    }
    match spec.strip_suffix('t') {
        Some(base) if base.starts_with(|c: char| c.is_ascii_digit()) => Flavor::FreeThreaded(base),
        _ => Flavor::CPython(spec),
    }
}

/// What a free-threaded build's base version takes in: a version (`3.14`, `3.14.2`) from 3.13,
/// when free-threaded builds start.
fn free_threaded(base: &str) -> Result<Option<PySpec>> {
    let parsed = pyspec::parse(base, "Python", false)?;
    let numbers: Vec<u64> = match &parsed {
        None => base
            .split('.')
            .filter_map(|part| part.parse().ok())
            .collect(),
        Some(PySpec::Prefix(numbers)) => numbers.clone(),
        Some(_) => bail!(
            "Python `{base}t` names a free-threaded build by a range; name a version, such as `3.14t`"
        ),
    };
    if numbers.len() < 2 || numbers[0] != 3 || numbers[1] < 13 {
        bail!("Python `{base}t`: free-threaded builds start at 3.13; name one such as `3.14t`");
    }
    Ok(parsed)
}

const PYTHON_TOOL: Tool = Tool {
    name: "Python",
    var: "CIGEN_PYTHON_VERSIONS_URL",
    url: "https://raw.githubusercontent.com/actions/python-versions/main",
    file: "versions-manifest.json",
    latest: false,
    parse: python_releases,
};

const UV_TOOL: Tool = Tool {
    name: "uv",
    var: "CIGEN_UV_VERSIONS_URL",
    url: "https://raw.githubusercontent.com/astral-sh/versions/main/v1",
    file: "uv.ndjson",
    latest: true,
    parse: uv_releases,
};

/// The releases in setup-python's `versions-manifest.json`, prereleases included.
fn python_releases(text: &str) -> Result<Vec<Release>> {
    #[derive(serde::Deserialize)]
    struct Entry {
        version: String,
        #[serde(default)]
        stable: bool,
    }
    let entries: Vec<Entry> =
        serde_json::from_str(text).context("Python's versions manifest isn't the JSON expected")?;
    Ok(entries
        .iter()
        .filter_map(|entry| {
            let version = pyspec::version(&entry.version)?;
            // An entry the manifest marks unstable is a prerelease, whatever its name says.
            (entry.stable || !version.is_stable()).then(|| Release {
                version,
                name: entry.version.trim().to_string(),
            })
        })
        .collect())
}

/// The stable releases in Astral's `uv.ndjson`, one JSON object a line.
fn uv_releases(text: &str) -> Result<Vec<Release>> {
    #[derive(serde::Deserialize)]
    struct Entry {
        version: String,
    }
    let mut releases = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let entry: Entry = serde_json::from_str(line)
            .context("uv's release list isn't the JSON lines expected")?;
        releases.extend(Release::stable(&entry.version));
    }
    Ok(releases)
}

/// Which tool a pin's `toolchain` names.
fn tool(toolchain: &str) -> &'static Tool {
    if toolchain == UV {
        &UV_TOOL
    } else {
        &PYTHON_TOOL
    }
}

/// Fails for a version cigen can't resolve, when loading the module.
pub fn check(toolchain: &str, spec: &str) -> Result<()> {
    if toolchain == UV {
        return pyspec::parse(spec, UV_TOOL.name, true).map(|_| ());
    }
    match flavor(spec) {
        Flavor::CPython(spec) => pyspec::parse(spec, PYTHON_TOOL.name, false).map(|_| ()),
        Flavor::FreeThreaded(base) => free_threaded(base).map(|_| ()),
        Flavor::PyPy(rest) => pypy::check(rest),
    }
}

/// The key a planner hands a resolved release on under (`python:3.12`), beside Node's, which
/// are keyed by their version alone.
pub fn planned_key(toolchain: &str, spec: &str) -> String {
    format!("{toolchain}:{spec}")
}

/// A loose version: the newest stable release it takes in, from the release list fetched once
/// per process, or the release the planner resolved it to.
pub(super) fn resolve(toolchain: &str, spec: &str, source: &Source) -> Resolution {
    let tool = tool(toolchain);
    let name = format!("{} `{}`", tool.name, spec.trim());
    let named = if toolchain == UV {
        Flavor::CPython(spec)
    } else {
        flavor(spec)
    };
    let (parsed, base, suffix) = match named {
        Flavor::PyPy(rest) => {
            return pypy::resolve(&name, &planned_key(toolchain, spec), rest, source);
        }
        Flavor::FreeThreaded(base) => (free_threaded(base), base, "t"),
        Flavor::CPython(spec) => (pyspec::parse(spec, tool.name, tool.latest), spec, ""),
    };
    let parsed = match parsed {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            let release = format!("{}{suffix}", base.trim());
            return Resolution {
                value: release.clone(),
                described: format!("{name}, an exact release"),
                release: Some(release),
            };
        }
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    match source {
        Source::Live => {}
        Source::AsOf { .. } | Source::Fixed { .. } => return fixed(&name),
    }
    if let Some(planned) =
        super::planned_node_release(&planned_key(toolchain, spec)).filter(|tag| {
            tag.strip_suffix(suffix)
                .and_then(pyspec::version)
                .is_some_and(|version| parsed.takes(&version))
        })
    {
        return Resolution {
            value: planned.clone(),
            described: format!("{name} ({planned}, as the planner resolved it)"),
            release: Some(planned),
        };
    }
    let newest = live(toolchain).map(|releases| newest(releases, &parsed));
    match newest {
        Ok(Some(release)) => {
            let release = format!("{}{suffix}", release.name);
            let which = if pyspec::stable(release.trim_end_matches('t')).is_some() {
                "the newest release it takes in"
            } else {
                "the newest prerelease it takes in, with no stable release yet"
            };
            Resolution {
                value: release.clone(),
                described: format!("{name} ({release}, {which})"),
                release: Some(release),
            }
        }
        Ok(None) => warn(unresolved(
            &name,
            &format!("no {} release satisfies it", tool.name),
        )),
        Err(error) => warn(unresolved(&name, error)),
    }
}

/// The newest stable release of `releases` that `spec` takes in, else the newest prerelease it
/// takes in, as setup-python's `allow-prereleases` picks.
fn newest<'a>(releases: &'a [Release], spec: &PySpec) -> Option<&'a Release> {
    let taken = |stable: bool| {
        releases
            .iter()
            .filter(move |release| release.version.is_stable() == stable)
            .filter(|release| spec.takes(&release.version))
            .max_by(|a, b| a.version.cmp(&b.version))
    };
    taken(true).or_else(|| taken(false))
}

fn warn(resolution: Resolution) -> Resolution {
    crate::report::warn(
        "unresolved_version",
        resolution.described.clone(),
        format!("warning: {}", resolution.described),
    );
    resolution
}

/// The tool's releases, fetched once per process with the short timeout: every hash step waits
/// on them.
fn live(toolchain: &str) -> std::result::Result<&'static [Release], &'static str> {
    static PYTHON_LIST: OnceLock<std::result::Result<Vec<Release>, String>> = OnceLock::new();
    static UV_LIST: OnceLock<std::result::Result<Vec<Release>, String>> = OnceLock::new();
    let (list, tool) = if toolchain == UV {
        (&UV_LIST, &UV_TOOL)
    } else {
        (&PYTHON_LIST, &PYTHON_TOOL)
    };
    list.get_or_init(|| fetch_releases(tool).map_err(|error| format!("{error:#}")))
        .as_ref()
        .map(Vec::as_slice)
        .map_err(String::as_str)
}

fn fetch_releases(tool: &Tool) -> Result<Vec<Release>> {
    let text = fetch(tool.var, tool.url, tool.file, TIMEOUT)?;
    let releases = (tool.parse)(&text)?;
    if !releases.iter().any(|release| release.version.is_stable()) {
        bail!("{}'s release list lists no stable releases", tool.name);
    }
    Ok(releases)
}

#[cfg(test)]
#[path = "python_tests.rs"]
mod tests;
