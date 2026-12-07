//! The baseline: findings a project has accepted (`cigen analyze baseline` writes it), so a
//! later run reports only what's new. Each entry is a finding's fingerprint and its rule's
//! version: a rule whose logic changes reports its findings as new once.

use super::Finding;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    pub accepted: Vec<Entry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub rule_version: u32,
    /// Why it's accepted, for the next reader.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// The accepted (fingerprint, rule version) pairs in the baseline at `path`.
pub fn read(path: &Path) -> Result<BTreeSet<(String, u32)>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading the baseline {}", path.display()))?;
    let baseline: Baseline = serde_yaml::from_str(&text)
        .with_context(|| format!("parsing the baseline {}", path.display()))?;
    Ok(baseline
        .accepted
        .into_iter()
        .map(|entry| (entry.id, entry.rule_version))
        .collect())
}

/// The baseline accepting every finding in `findings`, keeping the reasons of entries that
/// `previous` already had; with `prune`, entries no finding matches any more are dropped.
pub fn write(path: &Path, findings: &[Finding], prune: bool) -> Result<()> {
    let previous: Baseline = match std::fs::read_to_string(path) {
        Ok(text) => serde_yaml::from_str(&text)
            .with_context(|| format!("parsing the baseline {}", path.display()))?,
        Err(_) => Baseline::default(),
    };
    let mut entries: BTreeSet<Entry> = BTreeSet::new();
    for finding in findings {
        let reason = previous
            .accepted
            .iter()
            .find(|entry| entry.id == finding.id)
            .map(|entry| entry.reason.clone())
            .unwrap_or_default();
        entries.insert(Entry {
            id: finding.id.clone(),
            rule_version: finding.version,
            reason,
        });
    }
    if !prune {
        entries.extend(previous.accepted);
    }
    let baseline = Baseline {
        accepted: entries.into_iter().collect(),
    };
    let text = format!(
        "# cigen analyze baseline: findings this project accepts. `cigen analyze` reports only the\n\
         # rest. Rewrite it with `cigen analyze baseline`.\n{}",
        serde_yaml::to_string(&baseline)?
    );
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}
