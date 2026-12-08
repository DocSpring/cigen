//! Loose Python and uv versions (`3.12`, `>=3.12`, `0.13.x`, `latest`), each resolved to the
//! newest stable release it takes in: Python's from the manifest `actions/setup-python` installs
//! from, uv's from Astral's release list, which `astral-sh/setup-uv` reads. An exact release
//! (`3.12.8`) resolves to itself.
//!
//! Replay doesn't resolve them (`Source::AsOf` hashes them by name, as `--no-resolve` does):
//! Python's manifest has no release dates.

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
    parse: fn(&str) -> Result<Vec<Version>>,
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

/// The stable releases in setup-python's `versions-manifest.json`.
fn python_releases(text: &str) -> Result<Vec<Version>> {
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
        .filter(|entry| entry.stable)
        .filter_map(|entry| pyspec::stable(&entry.version))
        .collect())
}

/// The stable releases in Astral's `uv.ndjson`, one JSON object a line.
fn uv_releases(text: &str) -> Result<Vec<Version>> {
    #[derive(serde::Deserialize)]
    struct Entry {
        version: String,
    }
    let mut releases = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let entry: Entry = serde_json::from_str(line)
            .context("uv's release list isn't the JSON lines expected")?;
        releases.extend(pyspec::stable(&entry.version));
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
    let tool = tool(toolchain);
    pyspec::parse(spec, tool.name, tool.latest).map(|_| ())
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
    let name = format!("{} `{spec}`", tool.name);
    let parsed = match pyspec::parse(spec, tool.name, tool.latest) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            return Resolution {
                value: spec.trim().to_string(),
                described: format!("{name}, an exact release"),
                release: Some(spec.trim().to_string()),
            };
        }
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    match source {
        Source::Live => {}
        Source::AsOf { .. } | Source::Fixed { .. } => return fixed(&name),
    }
    if let Some(planned) = super::planned_node_release(&planned_key(toolchain, spec))
        .and_then(|tag| pyspec::stable(&tag))
        .filter(|version| parsed.takes(version))
    {
        return Resolution {
            value: planned.to_string(),
            described: format!("{name} ({planned}, as the planner resolved it)"),
            release: Some(planned.to_string()),
        };
    }
    let newest = live(toolchain).map(|releases| newest(releases, &parsed));
    match newest {
        Ok(Some(release)) => Resolution {
            value: release.to_string(),
            described: format!("{name} ({release}, the newest release it takes in)"),
            release: Some(release.to_string()),
        },
        Ok(None) => warn(unresolved(
            &name,
            &format!("no {} release satisfies it", tool.name),
        )),
        Err(error) => warn(unresolved(&name, error)),
    }
}

/// The newest of `releases` that `spec` takes in.
fn newest<'a>(releases: &'a [Version], spec: &PySpec) -> Option<&'a Version> {
    releases.iter().filter(|release| spec.takes(release)).max()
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
fn live(toolchain: &str) -> std::result::Result<&'static [Version], &'static str> {
    static PYTHON_LIST: OnceLock<std::result::Result<Vec<Version>, String>> = OnceLock::new();
    static UV_LIST: OnceLock<std::result::Result<Vec<Version>, String>> = OnceLock::new();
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

fn fetch_releases(tool: &Tool) -> Result<Vec<Version>> {
    let text = fetch(tool.var, tool.url, tool.file, TIMEOUT)?;
    let releases = (tool.parse)(&text)?;
    if releases.is_empty() {
        bail!("{}'s release list lists no stable releases", tool.name);
    }
    Ok(releases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_lists_stable_releases_only() {
        let text = r#"[{"version":"3.16.0-alpha.2","stable":false},{"version":"3.15.2","stable":true},{"version":"3.15.0-rc.3","stable":false}]"#;
        let releases = python_releases(text).unwrap();
        assert_eq!(releases, vec![pyspec::stable("3.15.2").unwrap()]);
    }

    #[test]
    fn the_newest_release_a_version_takes_in() {
        let releases = uv_releases(
            "{\"version\":\"0.14.0\"}\n{\"version\":\"0.13.14\"}\n{\"version\":\"0.13.2\"}\n",
        )
        .unwrap();
        let spec = pyspec::parse("0.13.x", "uv", true).unwrap().unwrap();
        assert_eq!(newest(&releases, &spec).unwrap().to_string(), "0.13.14");
        let latest = pyspec::parse("latest", "uv", true).unwrap().unwrap();
        assert_eq!(newest(&releases, &latest).unwrap().to_string(), "0.14.0");
    }
}
