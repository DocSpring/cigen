//! Loose Node versions: `22`, `22.11`, `lts/*`, `lts/jod`, `node`, or an npm range such as
//! `engines.node`'s `>=20 <23`. Each resolves to the newest release in Node's release index
//! (`https://nodejs.org/dist/index.json`) that it takes in, as nvm and `actions/setup-node` read
//! them. An exact version (`22.11.0`, `v22.11.0`) names one release and doesn't float.

use anyhow::{Context, Result, bail};
use nodejs_semver::{Range, Version};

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

/// `X.Y.Z`, with nothing loose in it.
fn is_exact(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"[
        {"version": "v23.3.0", "date": "2024-11-20", "lts": false},
        {"version": "v22.12.0", "date": "2024-12-03", "lts": "Jod"},
        {"version": "v22.11.0", "date": "2024-10-29", "lts": "Jod"},
        {"version": "v22.10.0", "date": "2024-10-16", "lts": false},
        {"version": "v20.18.1", "date": "2024-11-20", "lts": "Iron"},
        {"version": "v20.18.0", "date": "2024-10-03", "lts": "Iron"}
    ]"#;

    fn newest(spec: &str, date: Option<&str>) -> Option<String> {
        let index = NodeIndex::parse(INDEX).unwrap();
        let spec = parse_spec(spec).unwrap().expect("a loose spec");
        index.newest(&spec, date).map(|release| release.tag.clone())
    }

    #[test]
    fn loose_versions_resolve_to_the_newest_release_they_take_in() {
        assert_eq!(newest("22", None).as_deref(), Some("v22.12.0"));
        assert_eq!(newest("v22", None).as_deref(), Some("v22.12.0"));
        assert_eq!(newest("22.11", None).as_deref(), Some("v22.11.0"));
        assert_eq!(newest("20.x", None).as_deref(), Some("v20.18.1"));
        assert_eq!(newest(">=20 <23", None).as_deref(), Some("v22.12.0"));
        assert_eq!(newest("^20.18.0 || ^23", None).as_deref(), Some("v23.3.0"));
        assert_eq!(newest("node", None).as_deref(), Some("v23.3.0"));
        assert_eq!(newest("lts/*", None).as_deref(), Some("v22.12.0"));
        assert_eq!(newest("lts/Iron", None).as_deref(), Some("v20.18.1"));
        assert_eq!(newest("24", None), None);
    }

    #[test]
    fn a_date_leaves_out_later_releases() {
        assert_eq!(
            newest("22", Some("2024-11-01")).as_deref(),
            Some("v22.11.0")
        );
        // v22.10.0 wasn't an LTS release, so `lts/*` on that day is Iron.
        assert_eq!(
            newest("lts/*", Some("2024-10-20")).as_deref(),
            Some("v20.18.0")
        );
        assert_eq!(newest("22", Some("2024-01-01")), None);
    }

    #[test]
    fn exact_versions_dont_float_and_unreadable_ones_are_errors() {
        assert_eq!(parse_spec("22.11.0").unwrap(), None);
        assert_eq!(parse_spec("v22.11.0\n").unwrap(), None);
        for spec in ["lts/-1", "stable", "system", "lts/"] {
            let error = parse_spec(spec).unwrap_err().to_string();
            assert!(
                error.contains("isn't a version cigen can resolve"),
                "{spec}: {error}"
            );
        }
    }
}
