//! The `rust` module's cargo tools (`tools: [cargo-hack, cargo-deny@0.18]`), installed with
//! `taiki-e/install-action`. A tool with an exact version (`cargo-deny@0.18.3`) resolves to it.
//! A tool with no version, or a line (`cargo-hack@0.6`), resolves to the newest stable release
//! it takes in, so a new release reruns the job, as a floating Rust channel does.
//!
//! The releases come from install-action's own manifest of the tool, at the commit cigen pins
//! install-action to: that's the list install-action installs from. A tool with no manifest
//! there is one install-action installs with cargo-binstall, from crates.io, so its releases
//! come from the crates.io index.
//!
//! Replay doesn't resolve them (`Source::AsOf` hashes them by name, as Go's are): neither list
//! has release dates.

use super::{Resolution, Source, TIMEOUT, fixed, planned_node_release, unresolved};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// The `toolchain` of a cargo tool's pin. Its channel is the tool as written (`cargo-hack@0.6`).
pub const CARGO_TOOL: &str = "cargo_tool";

/// Where install-action's manifests are: `CIGEN_CARGO_TOOL_MANIFESTS_URL` (a `file://` directory
/// in tests), else the `manifests/` folder of the install-action commit cigen pins.
const MANIFESTS_VAR: &str = "CIGEN_CARGO_TOOL_MANIFESTS_URL";
/// Where the crates.io index is: `CIGEN_CRATES_INDEX_URL`, else crates.io's sparse index.
const INDEX_VAR: &str = "CIGEN_CRATES_INDEX_URL";
const INDEX_URL: &str = "https://index.crates.io";

/// A release, as `[major, minor, patch]`.
type Release = [u64; 3];

/// A tool as written: its name, and the version after `@`, if any.
#[derive(Debug, PartialEq)]
pub struct Tool<'a> {
    pub name: &'a str,
    pub version: Version,
}

#[derive(Debug, PartialEq)]
pub enum Version {
    /// No version: the newest release.
    Newest,
    /// A line (`0.6`, `1`): the newest release whose version starts with these numbers.
    Line(Vec<u64>),
    /// An exact release (`0.6.48`, `1.0.0-rc.1`), as written.
    Exact(String),
}

impl super::FloatingPin {
    /// A cargo tool of the `rust` module in `path` (`cargo-hack@0.6`), already checked with
    /// `check_cargo_tool`.
    pub fn cargo_tool(spec: String, path: &str) -> Self {
        Self {
            toolchain: CARGO_TOOL.to_string(),
            output: Some(super::cargo_tool_output(path, &spec)),
            channel: spec,
            host: None,
            given: None,
            login: None,
        }
    }
}

/// Reads `spec` (`cargo-hack`, `cargo-deny@0.18`, `cargo-nextest@0.9.100`).
pub fn parse(spec: &str) -> Result<Tool<'_>> {
    let (name, version) = match spec.split_once('@') {
        Some((name, version)) => (name, Some(version)),
        None => (spec, None),
    };
    let plain_name = !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !plain_name {
        bail!(
            "`{spec}` isn't a tool cigen can install: name it as install-action does, such as `cargo-hack` or `cargo-deny@0.18`"
        );
    }
    let Some(version) = version else {
        return Ok(Tool {
            name,
            version: Version::Newest,
        });
    };
    let (numbers, prerelease) = match version.split_once('-') {
        Some((numbers, prerelease)) => (numbers, Some(prerelease)),
        None => (version, None),
    };
    let parts: Vec<&str> = numbers.split('.').collect();
    let digits = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let prerelease_ok = prerelease.is_none_or(|pre| {
        !pre.is_empty()
            && pre
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    });
    let line: Option<Vec<u64>> = parts.iter().map(|part| part.parse().ok()).collect();
    match (parts.len(), parts.iter().all(digits), prerelease_ok, line) {
        (3, true, true, Some(_)) => Ok(Tool {
            name,
            version: Version::Exact(version.to_string()),
        }),
        (1 | 2, true, true, Some(line)) if prerelease.is_none() => Ok(Tool {
            name,
            version: Version::Line(line),
        }),
        _ => bail!(
            "`{spec}` has a version cigen can't resolve; use a release (`{name}@1.2.3`), a line (`{name}@1.2`) or none (`{name}`)"
        ),
    }
}

/// Fails for a tool cigen can't resolve, when loading the module.
pub fn check(spec: &str) -> Result<()> {
    parse(spec).map(|_| ())
}

/// A stable release's numbers (`0.6.48`), or `None` for a prerelease or anything else.
fn release(version: &str) -> Option<Release> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3
        || !parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let mut release = [0; 3];
    for (slot, part) in release.iter_mut().zip(&parts) {
        *slot = part.parse().ok()?;
    }
    Some(release)
}

fn display([major, minor, patch]: &Release) -> String {
    format!("{major}.{minor}.{patch}")
}

/// What the tool `spec` resolves to: its exact release, the newest one it takes in, or the
/// release the planner resolved it to.
pub(super) fn resolve(spec: &str, source: &Source) -> Resolution {
    let name = format!("the cargo tool `{spec}`");
    let tool = match parse(spec) {
        Ok(tool) => tool,
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    let line = match tool.version {
        Version::Exact(version) => {
            return Resolution {
                described: format!("{name}, an exact release"),
                value: version.clone(),
                release: Some(version),
            };
        }
        Version::Line(line) => line,
        Version::Newest => Vec::new(),
    };
    if !matches!(source, Source::Live) {
        return fixed(&name);
    }
    if let Some(planned) = planned_node_release(&super::python::planned_key(CARGO_TOOL, spec))
        .filter(|planned| release(planned).is_some_and(|r| r.starts_with(&line)))
    {
        return Resolution {
            value: planned.clone(),
            described: format!("{name} ({planned}, as the planner resolved it)"),
            release: Some(planned),
        };
    }
    let newest = live(tool.name).and_then(|(releases, from)| {
        releases
            .iter()
            .filter(|release| release.starts_with(&line))
            .max()
            .map(|release| (display(release), from))
            .ok_or_else(|| format!("no stable release in {from} satisfies it"))
    });
    match newest {
        Ok((release, from)) => Resolution {
            value: release.clone(),
            described: format!("{name} ({release}, the newest release it takes in, from {from})"),
            release: Some(release),
        },
        Err(error) => {
            let resolution = unresolved(&name, &error);
            crate::report::warn(
                "unresolved_version",
                resolution.described.clone(),
                format!("warning: {}", resolution.described),
            );
            resolution
        }
    }
}

/// A tool's stable releases and the list they came from, or why they couldn't be fetched.
type Fetched = std::result::Result<(Vec<Release>, &'static str), String>;

/// The tool's stable releases and the list they came from, fetched once per process.
fn live(tool: &str) -> Fetched {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Fetched>>> = OnceLock::new();
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    cache
        .entry(tool.to_string())
        .or_insert_with(|| fetch_releases(tool).map_err(|error| format!("{error:#}")))
        .clone()
}

fn fetch_releases(tool: &str) -> Result<(Vec<Release>, &'static str)> {
    let manifests = std::env::var(MANIFESTS_VAR).unwrap_or_else(|_| {
        let commit = crate::actions::INSTALL_ACTION
            .split_once('@')
            .map_or("main", |(_, commit)| commit);
        format!("https://raw.githubusercontent.com/taiki-e/install-action/{commit}/manifests")
    });
    let url = format!("{}/{tool}.json", manifests.trim_end_matches('/'));
    if let Some(text) = super::fetch::get_if_found(&url, TIMEOUT)? {
        let manifest: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&text)
            .with_context(|| {
                format!("install-action's manifest of `{tool}` isn't the JSON expected")
            })?;
        return Ok((
            manifest.keys().filter_map(|key| release(key)).collect(),
            "install-action's manifest",
        ));
    }
    let index = std::env::var(INDEX_VAR).unwrap_or_else(|_| INDEX_URL.to_string());
    let url = format!("{}/{}", index.trim_end_matches('/'), index_path(tool));
    let Some(text) = super::fetch::get_if_found(&url, TIMEOUT)? else {
        bail!(
            "install-action has no manifest of `{tool}`, and crates.io has no crate of that name"
        );
    };
    #[derive(serde::Deserialize)]
    struct Entry {
        vers: String,
        #[serde(default)]
        yanked: bool,
    }
    let mut releases = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let entry: Entry = serde_json::from_str(line).with_context(|| {
            format!("the crates.io index entry of `{tool}` isn't the JSON expected")
        })?;
        if !entry.yanked {
            releases.extend(release(&entry.vers));
        }
    }
    Ok((releases, "the crates.io index"))
}

/// The crate's file in the sparse index (`ca/rg/cargo-hack`, `3/s/syn`).
fn index_path(name: &str) -> String {
    match name.len() {
        1 => format!("1/{name}"),
        2 => format!("2/{name}"),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    }
}

#[cfg(test)]
#[path = "cargo_tool_tests.rs"]
mod tests;
