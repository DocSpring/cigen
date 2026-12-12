//! Loose Temurin versions (`21`, `21.0`, `21.0.5`), each resolved to the newest GA release it
//! takes in, from the Adoptium API that `actions/setup-java` installs Temurin from. The value is
//! the API's `semver` (`21.0.13+9.0.LTS`), which setup-java matches exactly when handed it. A
//! release with its build (`21.0.5+11`) resolves to itself.
//!
//! Replay doesn't resolve them (`Source::AsOf` hashes them by name, as `--no-resolve` does).

use super::{Resolution, Source, TIMEOUT, fixed, unresolved};
use anyhow::{Context, Result, bail};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The `toolchain` of a Temurin version's pin.
pub const TEMURIN: &str = "temurin";

/// The variable that points cigen elsewhere: a `file://` directory holding `<feature>.json` (in
/// tests), or another base URL for the query below.
const RELEASES_VAR: &str = "CIGEN_TEMURIN_RELEASES_URL";
const RELEASES_URL: &str = "https://api.adoptium.net/v3/info/release_versions";

/// A release as `[major, minor, security]` and its build identifiers, compared as semver
/// compares build metadata (numbers as numbers, before words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub numbers: [u64; 3],
    pub build: Vec<String>,
    /// As the API writes it, which setup-java takes.
    pub semver: String,
}

impl Ord for Release {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.numbers.cmp(&other.numbers).then_with(|| {
            for (a, b) in self.build.iter().zip(&other.build) {
                let order = match (a.parse::<u64>(), b.parse::<u64>()) {
                    (Ok(a), Ok(b)) => a.cmp(&b),
                    (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                    (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                    (Err(_), Err(_)) => a.cmp(b),
                };
                if order.is_ne() {
                    return order;
                }
            }
            self.build.len().cmp(&other.build.len())
        })
    }
}

impl PartialOrd for Release {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// The numbers a loose version starts with (`21.0` → `[21, 0]`), or `None` for a release with
/// its build.
pub fn prefix(spec: &str) -> Result<Option<Vec<u64>>> {
    if spec.contains('+') {
        return Ok(None);
    }
    let numbers: Option<Vec<u64>> = spec.split('.').map(|part| part.parse().ok()).collect();
    match numbers {
        Some(numbers) if (1..=3).contains(&numbers.len()) => Ok(Some(numbers)),
        _ => bail!("Temurin `{spec}` isn't a version cigen can resolve"),
    }
}

/// `semver` as a [`Release`], or `None` if it isn't `major.minor.security+build`.
pub fn release(semver: &str) -> Option<Release> {
    let (core, build) = semver.split_once('+').unwrap_or((semver, ""));
    let parts: Vec<u64> = core
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let numbers: [u64; 3] = parts.try_into().ok()?;
    Some(Release {
        numbers,
        build: build
            .split('.')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect(),
        semver: semver.to_string(),
    })
}

/// The releases in one page of the API's `release_versions`.
pub fn releases(text: &str) -> Result<Vec<Release>> {
    #[derive(serde::Deserialize)]
    struct Page {
        versions: Vec<Entry>,
    }
    #[derive(serde::Deserialize)]
    struct Entry {
        semver: String,
    }
    let page: Page =
        serde_json::from_str(text).context("Adoptium's release list isn't the JSON expected")?;
    Ok(page
        .versions
        .iter()
        .filter_map(|entry| release(&entry.semver))
        .collect())
}

/// The newest of `releases` that starts with `prefix`.
pub fn newest<'a>(releases: &'a [Release], prefix: &[u64]) -> Option<&'a Release> {
    releases
        .iter()
        .filter(|release| release.numbers.starts_with(prefix))
        .max()
}

/// A loose version: the newest GA release it takes in, or the release the planner resolved it to.
pub(super) fn resolve(spec: &str, source: &Source) -> Resolution {
    let name = format!("Temurin `{spec}`");
    let prefix = match prefix(spec) {
        Ok(Some(prefix)) => prefix,
        Ok(None) => {
            return Resolution {
                value: spec.to_string(),
                described: format!("{name}, an exact release"),
                release: Some(spec.to_string()),
            };
        }
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    match source {
        Source::Live => {}
        Source::AsOf { .. } | Source::Fixed { .. } => return fixed(&name),
    }
    if let Some(planned) = super::planned_node_release(&super::python::planned_key(TEMURIN, spec))
        .and_then(|semver| release(&semver))
        .filter(|release| release.numbers.starts_with(&prefix))
    {
        return Resolution {
            value: planned.semver.clone(),
            described: format!("{name} ({}, as the planner resolved it)", planned.semver),
            release: Some(planned.semver),
        };
    }
    match live(prefix[0]).map(|releases| newest(&releases, &prefix).cloned()) {
        Ok(Some(release)) => Resolution {
            value: release.semver.clone(),
            described: format!(
                "{name} ({}, the newest release it takes in)",
                release.semver
            ),
            release: Some(release.semver),
        },
        Ok(None) => warn(unresolved(&name, "no Temurin GA release satisfies it")),
        Err(error) => warn(unresolved(&name, &error)),
    }
}

fn warn(resolution: Resolution) -> Resolution {
    crate::report::warn(
        "unresolved_version",
        resolution.described.clone(),
        format!("warning: {}", resolution.described),
    );
    resolution
}

thread_local! {
    static FETCHED: RefCell<BTreeMap<u64, std::result::Result<Vec<Release>, String>>> =
        const { RefCell::new(BTreeMap::new()) };
}

/// The GA releases of one feature version, fetched once per process and feature.
fn live(feature: u64) -> std::result::Result<Vec<Release>, String> {
    FETCHED.with(|fetched| {
        fetched
            .borrow_mut()
            .entry(feature)
            .or_insert_with(|| fetch_feature(feature).map_err(|error| format!("{error:#}")))
            .clone()
    })
}

fn fetch_feature(feature: u64) -> Result<Vec<Release>> {
    let base = std::env::var(RELEASES_VAR).unwrap_or_else(|_| RELEASES_URL.to_string());
    let url = if base.starts_with("file://") {
        format!("{}/{feature}.json", base.trim_end_matches('/'))
    } else {
        // Newest first by version, so the first page holds the newest of each line in use.
        format!(
            "{base}?release_type=ga&vendor=eclipse&image_type=jdk&sort_method=DEFAULT&sort_order=DESC&page_size=50&version=%5B{feature}%2C{}%29",
            feature + 1
        )
    };
    let text = super::fetch::get(&url, TIMEOUT)?;
    let releases = releases(&text)?;
    if releases.is_empty() {
        bail!("Adoptium lists no Temurin {feature} GA release");
    }
    Ok(releases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_respin_is_newer_than_the_release_it_respins() {
        let page = r#"{"versions":[{"semver":"21.0.13+9.0.LTS"},{"semver":"21.0.13+100000002.0.LTS"},{"semver":"21.0.12+7.0.LTS"},{"semver":"21.0.5+11.0.LTS"}]}"#;
        let releases = releases(page).unwrap();
        assert_eq!(
            newest(&releases, &[21]).unwrap().semver,
            "21.0.13+100000002.0.LTS"
        );
        assert_eq!(
            newest(&releases, &[21, 0, 5]).unwrap().semver,
            "21.0.5+11.0.LTS"
        );
        assert!(newest(&releases, &[22]).is_none());
    }

    #[test]
    fn a_release_with_its_build_is_exact() {
        assert_eq!(prefix("21.0.5+11").unwrap(), None);
        assert_eq!(prefix("21").unwrap(), Some(vec![21]));
        assert_eq!(prefix("21.0.5").unwrap(), Some(vec![21, 0, 5]));
        assert!(prefix("latest").is_err());
    }
}
