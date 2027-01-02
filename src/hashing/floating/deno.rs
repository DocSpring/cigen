//! Loose Deno versions (`2`, `2.x`, `2.1`, `2.1.x`, each maybe with a leading `v`), each resolved
//! to the newest stable release it takes in, from Deno's release list
//! (`https://dl.deno.land/versions.json`), the list `denoland/setup-deno` picks a range from. An
//! exact release (`2.1.4`) resolves to itself.
//!
//! setup-deno reads a version with `semver.validRange` and installs `semver.maxSatisfying`, which
//! skips prereleases: `2` and `2.x` both take in every stable 2.y.z, and `2.1` every 2.1.z. cigen
//! takes in the same releases. A prerelease (`2.0.0-rc.1`) in the list is never a match.
//!
//! Replay doesn't resolve them (`Source::AsOf` hashes them by name, as `--no-resolve` does): the
//! release list has no release dates.

use super::{Resolution, Source, TIMEOUT, fixed, unresolved};
use anyhow::{Context, Result, bail};
use std::sync::OnceLock;

/// The `toolchain` of a Deno version's pin.
pub const DENO: &str = "deno";

/// The variable that points cigen at another release list: a whole URL (a `file://` path in
/// tests).
const RELEASES_VAR: &str = "CIGEN_DENO_RELEASES_URL";
const RELEASES_URL: &str = "https://dl.deno.land/versions.json";

/// A Deno release, as `[major, minor, patch]`.
pub type Release = [u64; 3];

/// What `spec` takes in: the numbers every release it takes in starts with (`2.1` → `[2, 1]`),
/// or `None` if it names one release (`2.1.4`).
pub fn parse(spec: &str) -> Result<Option<Vec<u64>>> {
    let spec = spec.trim();
    let bare = spec.strip_prefix('v').unwrap_or(spec);
    let numbers = bare.strip_suffix(".x").unwrap_or(bare);
    let parts: Vec<&str> = numbers.split('.').collect();
    let plain = |part: &&str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    if parts.len() > 3 || !parts.iter().all(plain) {
        bail!(
            "Deno `{spec}` isn't a version cigen can resolve; use a release (`2.1.4`) or a line (`2`, `2.x`, `2.1`, `2.1.x`). A channel (`canary`, `rc`, `lts`, `latest`), a commit or a range with operators (`^2.1`, `>=2`) moves without any file changing, so cigen can't hash it"
        );
    }
    let release: Vec<u64> = parts.iter().filter_map(|part| part.parse().ok()).collect();
    if release.len() != parts.len() {
        bail!("Deno `{spec}` has a number too large to be a version");
    }
    if release.len() == 3 && numbers == bare {
        return Ok(None);
    }
    if release.len() == 3 {
        bail!(
            "Deno `{spec}` names a release and a wildcard; write `{numbers}`, or a line such as `2.1`"
        );
    }
    Ok(Some(release))
}

/// A version in Deno's list (`v2.1.4`) as numbers, or `None` for a prerelease (`v2.0.0-rc.1`)
/// or anything else.
pub fn release(name: &str) -> Option<Release> {
    let numbers = name.trim().strip_prefix('v')?;
    let parts: Vec<&str> = numbers.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut release = [0; 3];
    for (slot, part) in release.iter_mut().zip(&parts) {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    Some(release)
}

/// `release` as setup-deno takes it (`2.1.4`).
pub fn display(release: &Release) -> String {
    let [major, minor, patch] = release;
    format!("{major}.{minor}.{patch}")
}

/// The stable releases in Deno's release list (`{"cli": ["v2.1.4", ...]}`).
fn releases(text: &str) -> Result<Vec<Release>> {
    #[derive(serde::Deserialize)]
    struct List {
        cli: Vec<String>,
    }
    let list: List =
        serde_json::from_str(text).context("Deno's release list isn't the JSON expected")?;
    Ok(list.cli.iter().filter_map(|name| release(name)).collect())
}

/// Fails for a version cigen can't resolve, when loading the module.
pub fn check(spec: &str) -> Result<()> {
    parse(spec).map(|_| ())
}

/// A loose version: the newest stable release it takes in, from the release list fetched once
/// per process, or the release the planner resolved it to. With no release it takes in, the
/// hash is used once and the job runs: an older release is never taken instead.
pub(super) fn resolve(spec: &str, source: &Source) -> Resolution {
    let name = format!("Deno `{spec}`");
    let prefix = match parse(spec) {
        Ok(Some(prefix)) => prefix,
        Ok(None) => {
            let exact = spec.trim().trim_start_matches('v').to_string();
            return Resolution {
                value: exact.clone(),
                described: format!("{name}, an exact release"),
                release: Some(exact),
            };
        }
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    match source {
        Source::Live => {}
        Source::AsOf { .. } | Source::Fixed { .. } => return fixed(&name),
    }
    if let Some(planned) = super::planned_node_release(&super::python::planned_key(DENO, spec))
        .and_then(|tag| release(&format!("v{}", tag.trim_start_matches('v'))))
        .filter(|release| release.starts_with(&prefix))
    {
        let planned = display(&planned);
        return Resolution {
            value: planned.clone(),
            described: format!("{name} ({planned}, as the planner resolved it)"),
            release: Some(planned),
        };
    }
    match live().map(|releases| newest(releases, &prefix)) {
        Ok(Some(release)) => {
            let release = display(release);
            Resolution {
                value: release.clone(),
                described: format!("{name} ({release}, the newest release it takes in)"),
                release: Some(release),
            }
        }
        Ok(None) => warn(unresolved(&name, "no stable Deno release satisfies it")),
        Err(error) => warn(unresolved(&name, error)),
    }
}

/// The newest of `releases` that starts with `prefix`.
fn newest<'a>(releases: &'a [Release], prefix: &[u64]) -> Option<&'a Release> {
    releases
        .iter()
        .filter(|release| release.starts_with(prefix))
        .max()
}

fn warn(resolution: Resolution) -> Resolution {
    crate::report::warn(
        "unresolved_version",
        resolution.described.clone(),
        format!("warning: {}", resolution.described),
    );
    resolution
}

/// Deno's stable releases, fetched once per process with the short timeout: every hash step
/// waits on them.
fn live() -> std::result::Result<&'static [Release], &'static str> {
    static LIST: OnceLock<std::result::Result<Vec<Release>, String>> = OnceLock::new();
    LIST.get_or_init(|| fetch_releases().map_err(|error| format!("{error:#}")))
        .as_ref()
        .map(Vec::as_slice)
        .map_err(String::as_str)
}

fn fetch_releases() -> Result<Vec<Release>> {
    let text = super::fetch::fetch_url(RELEASES_VAR, RELEASES_URL, TIMEOUT)?;
    let releases = releases(&text)?;
    if releases.is_empty() {
        bail!("Deno's release list lists no stable releases");
    }
    Ok(releases)
}

#[cfg(test)]
mod tests;
