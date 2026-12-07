//! Loose Node versions: `22`, `22.11`, `lts/*`, `lts/jod`, `node`, or an npm range such as
//! `engines.node`'s `>=20 <23`. Each resolves to the newest release in Node's release index
//! (`https://nodejs.org/dist/index.json`) that it takes in, as nvm and `actions/setup-node` read
//! them. An exact version (`22.11.0`, `v22.11.0`) names one release and doesn't float.

use super::{Resolution, Source, TIMEOUT, fetch, fixed, unresolved};
use anyhow::{Context, Result, bail};
use nodejs_semver::{Range, Version};
use std::sync::OnceLock;
use std::time::Duration;

/// Where Node's release index is: `CIGEN_NODE_DIST_URL` (a `file://` directory in tests), else
/// `https://nodejs.org/dist`. The index is `index.json` there.
const NODE_DIST_URL_VAR: &str = "CIGEN_NODE_DIST_URL";
const NODE_DIST_URL: &str = "https://nodejs.org/dist";

/// What a loose version takes in.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeSpec {
    /// `node`, `latest`, `current`: the newest release.
    Latest,
    /// `lts/*`, `lts`: the newest LTS release.
    Lts,
    /// `lts/<codename>` (`lts/jod`): the newest release of that LTS line.
    LtsLine(String),
    /// `22`, `22.11`, `^22.11.0`, `>=20 <23`, `20 || 22`.
    Range(Range),
}

/// What `spec` takes in, or `None` if it names one release. Fails for a spec cigen can't read,
/// such as nvm's relative `lts/-1` or a word like `stable`.
pub fn parse_spec(spec: &str) -> Result<Option<NodeSpec>> {
    let spec = spec.trim();
    let lower = spec.to_ascii_lowercase();
    let parsed = match lower.as_str() {
        "node" | "latest" | "current" => NodeSpec::Latest,
        "lts" | "lts/*" => NodeSpec::Lts,
        _ => {
            if let Some(line) = lower.strip_prefix("lts/") {
                // setup-node and nvm read `lts/-N` as the LTS line N before the newest, so it
                // moves to another line when a new one starts: name the line instead.
                if let Some(back) = line.strip_prefix('-')
                    && !back.is_empty()
                    && back.chars().all(|c| c.is_ascii_digit())
                {
                    bail!(
                        "Node `{spec}` isn't a version cigen can resolve: it means the LTS line {back} before the newest, which changes when a new LTS line starts; name the line by its codename (`lts/iron`) or its major version (`20`)"
                    );
                }
                if line.is_empty() || !line.chars().all(|c| c.is_ascii_alphabetic()) {
                    bail!(
                        "Node `{spec}` isn't a version cigen can resolve; name an LTS line by its codename (`lts/jod`), or use `lts/*` or a version"
                    );
                }
                NodeSpec::LtsLine(line.to_string())
            } else {
                let version = lower.strip_prefix('v').unwrap_or(&lower);
                if is_exact(version) {
                    return Ok(None);
                }
                let range = Range::parse(version).map_err(|_| {
                    anyhow::anyhow!(
                        "Node `{spec}` isn't a version cigen can resolve; use a version (`22`, `22.11.0`), `lts/*`, an LTS codename (`lts/jod`) or an npm range (`>=20 <23`)"
                    )
                })?;
                NodeSpec::Range(range)
            }
        }
    };
    Ok(Some(parsed))
}

/// `X.Y.Z`, with nothing loose in it, and maybe a prerelease or build suffix (`25.0.0-rc.1`).
fn is_exact(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or(version);
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

/// One release in the index.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeRelease {
    /// As the index writes it: `v22.12.0`.
    pub tag: String,
    version: Version,
    /// The day it was published (`YYYY-MM-DD`).
    date: String,
    /// The LTS line's codename, lowercased, if it was published as an LTS release.
    lts: Option<String>,
}

/// Every Node release, from `index.json`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NodeIndex {
    releases: Vec<NodeRelease>,
}

impl NodeIndex {
    pub fn parse(text: &str) -> Result<Self> {
        #[derive(serde::Deserialize)]
        struct Entry {
            version: String,
            date: String,
            #[serde(default)]
            lts: serde_json::Value,
        }
        let entries: Vec<Entry> =
            serde_json::from_str(text).context("Node's release index isn't the JSON expected")?;
        let mut releases = Vec::new();
        for entry in entries {
            let Ok(version) = Version::parse(entry.version.trim_start_matches('v')) else {
                continue;
            };
            let lts = match entry.lts {
                serde_json::Value::String(name) => Some(name.to_ascii_lowercase()),
                _ => None,
            };
            releases.push(NodeRelease {
                tag: entry.version,
                version,
                date: entry.date,
                lts,
            });
        }
        if releases.is_empty() {
            bail!("Node's release index lists no releases");
        }
        Ok(Self { releases })
    }

    /// The LTS line `version` was published in, if the index lists it as an LTS release.
    fn lts_of(&self, version: &Version) -> Option<&str> {
        self.releases
            .iter()
            .find(|release| &release.version == version)
            .and_then(|release| release.lts.as_deref())
    }

    /// The newest release `spec` takes in, published on or before `date` if one is given.
    pub fn newest(&self, spec: &NodeSpec, date: Option<&str>) -> Option<&NodeRelease> {
        self.releases
            .iter()
            .filter(|release| date.is_none_or(|date| release.date.as_str() <= date))
            .filter(|release| release.version.pre_release().is_empty())
            .filter(|release| match spec {
                NodeSpec::Latest => true,
                NodeSpec::Lts => release.lts.is_some(),
                NodeSpec::LtsLine(line) => release.lts.as_deref() == Some(line),
                NodeSpec::Range(range) => range.satisfies(&release.version),
            })
            .max_by(|a, b| a.version.cmp(&b.version))
    }
}

/// A loose Node version: the newest release it takes in, from the index fetched once per
/// process, or as of the replayed commit's date.
pub(super) fn resolve(spec: &str, source: &Source) -> Resolution {
    let name = format!("Node `{spec}`");
    let parsed = match parse_spec(spec) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            return Resolution {
                value: spec.to_string(),
                described: format!("{name}, an exact release"),
                release: Some(spec.trim().trim_start_matches('v').to_string()),
            };
        }
        Err(error) => return unresolved(&name, &format!("{error:#}")),
    };
    if let Source::Live = source
        && let Some(tag) = super::planned_node_release(spec)
        && let Some(planned) = planned(
            spec,
            &parsed,
            &tag,
            matches!(parsed, NodeSpec::Lts | NodeSpec::LtsLine(_))
                .then(|| live_node_index().ok())
                .flatten(),
        )
    {
        return planned;
    }
    let (index, date) = match source {
        Source::Live => match live_node_index() {
            Ok(index) => (index, None),
            Err(error) => {
                let resolution = unresolved(&name, error);
                crate::report::warn(
                    "unresolved_version",
                    resolution.described.clone(),
                    format!("warning: {}", resolution.described),
                );
                return resolution;
            }
        },
        Source::AsOf { date, channels } => match channels.node_index() {
            Ok(index) => (index, Some(date.as_str())),
            Err(error) => return unresolved(&name, error),
        },
        Source::Fixed { .. } => return fixed(&name),
    };
    let when = date.map_or(String::new(), |date| format!(" as of {date}"));
    match index.newest(&parsed, date) {
        Some(release) => Resolution {
            value: release.tag.clone(),
            described: format!(
                "{name}{when} ({}, the newest release it takes in)",
                release.tag
            ),
            release: Some(release.version.to_string()),
        },
        // setup-node would fail to install it; the job runs, and says why.
        None => {
            let resolution = unresolved(&name, &format!("no Node release{when} satisfies it"));
            if date.is_none() {
                crate::report::warn(
                    "unresolved_version",
                    resolution.described.clone(),
                    format!("warning: {}", resolution.described),
                );
            }
            resolution
        }
    }
}

/// The release a planner resolved `spec` to, if `tag` is a stable release `spec` takes in.
/// Whether a release is LTS, and of which line, is in the index alone: `index` is the job's own,
/// which lists every release the planner's did, since the index only grows. Without it, an LTS
/// form takes no planned release, and the job resolves it itself.
fn planned(
    text: &str,
    spec: &NodeSpec,
    tag: &str,
    index: Option<&NodeIndex>,
) -> Option<Resolution> {
    let version = Version::parse(tag.trim_start_matches('v')).ok()?;
    let lts = || index.and_then(|index| index.lts_of(&version));
    let fits = version.pre_release().is_empty()
        && match spec {
            NodeSpec::Range(range) => range.satisfies(&version),
            NodeSpec::Latest => true,
            NodeSpec::Lts => lts().is_some(),
            NodeSpec::LtsLine(line) => lts() == Some(line.as_str()),
        };
    fits.then(|| Resolution {
        value: format!("v{version}"),
        described: format!("Node `{text}` (v{version}, as the planner resolved it)"),
        release: Some(version.to_string()),
    })
}

/// Node's release index, fetched once per process with the short timeout: every hash step
/// waits on it.
fn live_node_index() -> std::result::Result<&'static NodeIndex, &'static str> {
    static INDEX: OnceLock<std::result::Result<NodeIndex, String>> = OnceLock::new();
    INDEX
        .get_or_init(|| fetch_index(TIMEOUT).map_err(|error| format!("{error:#}")))
        .as_ref()
        .map_err(String::as_str)
}

/// The index, waiting at most `timeout`.
pub(super) fn fetch_index(timeout: Duration) -> Result<NodeIndex> {
    let text = fetch(NODE_DIST_URL_VAR, NODE_DIST_URL, "index.json", timeout)?;
    NodeIndex::parse(&text)
}

#[cfg(test)]
mod tests;
