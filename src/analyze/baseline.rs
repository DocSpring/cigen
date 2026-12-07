//! The baseline: findings a project has accepted (`cigen analyze --write-baseline` writes it), so a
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

/// The baseline at `path`: none when there's no file; any other error is an error, so a
/// baseline cigen can't read is never overwritten as if it were empty.
fn load(path: &Path) -> Result<Baseline> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_yaml::from_str(&text)
            .with_context(|| format!("parsing the baseline {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Baseline::default()),
        Err(error) => {
            Err(error).with_context(|| format!("reading the baseline {}", path.display()))
        }
    }
}

/// The rule an entry's id names: what comes before its `:`.
fn rule_of(id: &str) -> &str {
    id.split_once(':').map_or(id, |(rule, _)| rule)
}

/// The accepted (fingerprint, rule version) pairs in the baseline at `path`, warning about
/// entries for rules cigen doesn't have (a typo, or a rule retired since).
pub fn read(path: &Path, rules: &[String]) -> Result<BTreeSet<(String, u32)>> {
    let baseline = load(path)?;
    let unknown: BTreeSet<&str> = baseline
        .accepted
        .iter()
        .map(|entry| rule_of(&entry.id))
        .filter(|rule| !rules.iter().any(|r| r == rule))
        .collect();
    for rule in unknown {
        let message = format!(
            "the baseline {} has entries for `{rule}`, which isn't a rule",
            path.display()
        );
        crate::report::warn(
            "analyze_baseline_unknown_rule",
            message.clone(),
            format!("warning: {message}"),
        );
    }
    Ok(baseline
        .accepted
        .into_iter()
        .map(|entry| (entry.id, entry.rule_version))
        .collect())
}

/// The baseline accepting every finding in `findings`, keeping the reasons of entries the file
/// already had; with `prune`, entries of the rules that `ran` that no finding matches any more
/// are dropped, and other rules' entries stay.
pub fn write(path: &Path, findings: &[Finding], prune: bool, ran: &[String]) -> Result<()> {
    let previous = load(path)?;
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
    let found: BTreeSet<&str> = findings.iter().map(|finding| finding.id.as_str()).collect();
    for entry in previous.accepted {
        let checked = prune && ran.iter().any(|rule| rule == rule_of(&entry.id));
        if !checked && !found.contains(entry.id.as_str()) {
            entries.insert(entry);
        }
    }
    let baseline = Baseline {
        accepted: entries.into_iter().collect(),
    };
    let text = format!(
        "# cigen analyze baseline: findings this project accepts. `cigen analyze` reports only the\n\
         # rest. Rewrite it with `cigen analyze --write-baseline`.\n{}",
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
