//! Loose Go versions (`1.22`, `1.22.x`, `1`), each resolved to the newest stable release it takes
//! in, from Go's own release list (`https://go.dev/dl/?mode=json&include=all`), the downloads
//! `actions/setup-go` falls back to. An exact release (`1.22.3`) resolves to itself.
//!
//! Replay doesn't resolve them (`Source::AsOf` hashes them by name, as `--no-resolve` does): the
//! release list has no release dates.

use super::{Resolution, Source, TIMEOUT, fixed, unresolved};
use anyhow::{Context, Result, bail};
use std::sync::OnceLock;

/// The `toolchain` of a Go version's pin.
pub const GO: &str = "go";

/// The variable that points cigen at another release list: a whole URL (a `file://` path in
/// tests).
const RELEASES_VAR: &str = "CIGEN_GO_RELEASES_URL";
const RELEASES_URL: &str = "https://go.dev/dl/?mode=json&include=all";

/// A Go release, as `[major, minor, patch]`.
pub type Release = [u64; 3];

/// What `spec` takes in: the numbers every release it takes in starts with (`1.22` → `[1, 22]`),
/// or `None` if it names one release (`1.22.3`).
pub fn parse(spec: &str) -> Result<Option<Vec<u64>>> {
    let spec = spec.trim();
    let numbers = spec.strip_suffix(".x").unwrap_or(spec);
    let parts: Vec<&str> = numbers.split('.').collect();
    let plain = |part: &&str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    if parts.len() > 3 || !parts.iter().all(plain) {
        bail!(
            "Go `{spec}` isn't a version cigen can resolve; use a release (`1.22.3`) or a line (`1.22`, `1.22.x`)"
        );
    }
    let release: Vec<u64> = parts.iter().filter_map(|part| part.parse().ok()).collect();
    if release.len() != parts.len() {
        bail!("Go `{spec}` has a number too large to be a version");
    }
    if release.len() == 3 && numbers == spec {
        return Ok(None);
    }
    if release.len() == 3 {
        bail!(
            "Go `{spec}` names a release and a wildcard; write `{numbers}`, or a line such as `1.22`"
        );
    }
    Ok(Some(release))
}

/// A release name in Go's list (`go1.22.3`; `go1.20` and `go1` for the first releases of their
/// lines) as numbers, or `None` for a prerelease (`go1.24rc1`) or anything else.
pub fn release(name: &str) -> Option<Release> {
    let numbers = name.trim().strip_prefix("go")?;
    let mut release = [0; 3];
    let parts: Vec<&str> = numbers.split('.').collect();
    if parts.len() > 3 {
        return None;
    }
    for (slot, part) in release.iter_mut().zip(&parts) {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    Some(release)
}

/// `release` as setup-go takes it (`1.22.3`).
pub fn display(release: &Release) -> String {
    let [major, minor, patch] = release;
    format!("{major}.{minor}.{patch}")
}

/// The stable releases in Go's release list.
fn releases(text: &str) -> Result<Vec<Release>> {
    #[derive(serde::Deserialize)]
    struct Entry {
        version: String,
        #[serde(default)]
        stable: bool,
    }
    let entries: Vec<Entry> =
        serde_json::from_str(text).context("Go's release list isn't the JSON expected")?;
    Ok(entries
        .iter()
        .filter(|entry| entry.stable)
        .filter_map(|entry| release(&entry.version))
        .collect())
}

/// Fails for a version cigen can't resolve, when loading the module.
pub fn check(spec: &str) -> Result<()> {
    parse(spec).map(|_| ())
}

/// A loose version: the newest stable release it takes in, from the release list fetched once
/// per process, or the release the planner resolved it to.
pub(super) fn resolve(spec: &str, source: &Source) -> Resolution {
    let name = format!("Go `{spec}`");
    let prefix = match parse(spec) {
        Ok(Some(prefix)) => prefix,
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
    if let Some(planned) = super::planned_node_release(&super::python::planned_key(GO, spec))
        .and_then(|tag| release(&format!("go{}", tag.trim_start_matches("go"))))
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
        Ok(None) => warn(unresolved(&name, "no Go release satisfies it")),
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

/// Go's stable releases, fetched once per process with the short timeout: every hash step waits
/// on them.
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
        bail!("Go's release list lists no stable releases");
    }
    Ok(releases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_float_and_releases_dont() {
        assert_eq!(parse("1.22").unwrap(), Some(vec![1, 22]));
        assert_eq!(parse("1.22.x").unwrap(), Some(vec![1, 22]));
        assert_eq!(parse("1.x").unwrap(), Some(vec![1]));
        assert_eq!(parse("1").unwrap(), Some(vec![1]));
        assert_eq!(parse("1.22.3").unwrap(), None);
    }

    #[test]
    fn other_words_are_refused() {
        for spec in [
            "", "stable", "go1.22", "1.22rc1", "^1.22", ">=1.22", "1..2", "1.22.3.x", "1.2.3.4",
        ] {
            assert!(parse(spec).is_err(), "{spec}");
        }
    }

    #[test]
    fn release_names_read_as_numbers() {
        assert_eq!(release("go1.22.3"), Some([1, 22, 3]));
        assert_eq!(release("go1.20"), Some([1, 20, 0]));
        assert_eq!(release("go1"), Some([1, 0, 0]));
        assert_eq!(release("go1.24rc1"), None);
        assert_eq!(release("go1.9beta2"), None);
        assert_eq!(release("1.22.3"), None);
    }

    #[test]
    fn the_list_gives_stable_releases_and_the_newest_one_a_line_takes_in() {
        let text = r#"[{"version":"go1.24rc1","stable":false},{"version":"go1.23.4","stable":true},
            {"version":"go1.22.10","stable":true},{"version":"go1.22.9","stable":true},
            {"version":"go1.20","stable":true}]"#;
        let list = releases(text).unwrap();
        assert_eq!(list.len(), 4);
        assert_eq!(newest(&list, &[1, 22]), Some(&[1, 22, 10]));
        assert_eq!(newest(&list, &[1]), Some(&[1, 23, 4]));
        assert_eq!(newest(&list, &[1, 20]), Some(&[1, 20, 0]));
        assert_eq!(newest(&list, &[1, 21]), None);
        assert_eq!(display(&[1, 22, 10]), "1.22.10");
    }
}
