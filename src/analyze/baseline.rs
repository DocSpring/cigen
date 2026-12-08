//! The baseline: findings a project has accepted (`cigen analyze --write-baseline` writes it), so a
//! later run reports only what's new. Each entry is a finding's fingerprint and its rule's
//! version: a rule whose logic changes reports its findings as new once.

use super::Finding;
use anyhow::{Context, Result, bail};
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
/// baseline cigen can't read is never overwritten as if it were empty. Like a workflow file, it
/// must be a regular file inside `root`, at most the workflow files' size limit.
fn load(root: &Path, path: &Path) -> Result<Baseline> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Baseline::default());
        }
        Err(error) => {
            return Err(error).with_context(|| format!("reading the baseline {}", path.display()));
        }
    };
    check_inside(root, path)?;
    if !meta.file_type().is_file() {
        bail!(
            "the baseline {} isn't a regular file (a link, or a device): cigen reads only regular \
             files inside the repository",
            path.display()
        );
    }
    // Opened without following a link, in case one was swapped in since the check, and read
    // up to the size limit.
    let bytes = super::safe_file::read(path, super::facts::files::MAX_BYTES)
        .map_err(|error| anyhow::anyhow!("reading the baseline {}: {error}", path.display()))?;
    let text = String::from_utf8(bytes)
        .with_context(|| format!("reading the baseline {}", path.display()))?;
    serde_yaml::from_str(&text).with_context(|| format!("parsing the baseline {}", path.display()))
}

/// Refuses a baseline path outside `root` (canonical), or one reached through a link that leads
/// out of it: the nearest part of the path that exists must resolve inside `root`.
fn check_inside(root: &Path, path: &Path) -> Result<()> {
    let outside = || {
        anyhow::anyhow!(
            "the baseline {} isn't inside the repository (or a link leads out of it): keep it \
             under {}",
            path.display(),
            root.display()
        )
    };
    if !path.starts_with(root) {
        return Err(outside());
    }
    let existing = path
        .ancestors()
        .find(|part| std::fs::symlink_metadata(part).is_ok())
        .ok_or_else(outside)?;
    // The file itself may be a link (refused as not a regular file); judge its directory.
    let dir = if existing == path {
        path.parent().ok_or_else(outside)?
    } else {
        existing
    };
    let real = dir.canonicalize().map_err(|_| outside())?;
    if real.starts_with(root) {
        Ok(())
    } else {
        Err(outside())
    }
}

/// The rule an entry's id names: what comes before its `:`.
fn rule_of(id: &str) -> &str {
    id.split_once(':').map_or(id, |(rule, _)| rule)
}

/// The accepted (fingerprint, rule version) pairs in the baseline at `path`, warning about
/// entries for rules cigen doesn't have (a typo, or a rule retired since).
pub fn read(root: &Path, path: &Path, rules: &[String]) -> Result<BTreeSet<(String, u32)>> {
    let baseline = load(root, path)?;
    let unknown: BTreeSet<&str> = baseline
        .accepted
        .iter()
        .map(|entry| rule_of(&entry.id))
        .filter(|rule| !rules.iter().any(|r| r == rule))
        .collect();
    for rule in unknown {
        // The baseline is a committed file and the path a command-line argument: both are
        // printed with hidden characters escaped, so neither can rewrite the terminal.
        let message = format!(
            "the baseline {} has entries for `{}`, which isn't a rule",
            super::text::escape(&path.display().to_string()),
            super::text::escape(rule)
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
pub fn write(
    root: &Path,
    path: &Path,
    findings: &[Finding],
    prune: bool,
    ran: &[String],
) -> Result<()> {
    check_inside(root, path)?;
    let previous = load(root, path)?;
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
    // `load` refused a link or a device at `path`, and `check_inside` a directory that leads
    // out of the repository. `replace` makes missing directories and opens each without
    // following a link, and the rename replaces whatever is at `path` by now, so a link swapped
    // in since is never written through.
    super::safe_file::replace(root, path, &text)
        .with_context(|| format!("writing {}", path.display()))
}
