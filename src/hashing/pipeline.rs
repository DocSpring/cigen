//! Pipeline values (CircleCI's `<< pipeline.parameters.suite >>`, `<< pipeline.git.branch >>`)
//! that a job uses. CircleCI fills them in when it compiles the config, so the files and config
//! a job's hash covers are the same whatever the value; the value itself goes into the digest of
//! each job that uses it. It goes into that job's own digest, so a job that needs it changes
//! with it too, through the needed job's digest.

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The values given (`--pipeline-value NAME=VALUE`) and which jobs use which
/// (`--uses-pipeline-value JOB=NAME`, by config id).
#[derive(Debug, Default, Clone)]
pub struct PipelineValues {
    values: BTreeMap<String, String>,
    uses: BTreeMap<String, BTreeSet<String>>,
}

pub(super) static NONE: PipelineValues = PipelineValues {
    values: BTreeMap::new(),
    uses: BTreeMap::new(),
};

impl PipelineValues {
    /// Parses `--pipeline-value NAME=VALUE`s and `--uses-pipeline-value JOB=NAME`s. A name is
    /// `pipeline.` and the rest, and holds no `=`, so the first `=` splits a value exactly,
    /// whatever its text; job ids hold no `=` either.
    pub fn parse(values: &[String], uses: &[String]) -> Result<Self> {
        let mut parsed = Self::default();
        for arg in values {
            match arg.split_once('=') {
                Some((name, value)) if is_name(name) => {
                    parsed.values.insert(name.to_string(), value.to_string());
                }
                _ => bail!(
                    "`--pipeline-value {}` must be `pipeline.<name>=<value>` (`pipeline.parameters.suite=quick`)",
                    arg.lines().next().unwrap_or_default()
                ),
            }
        }
        for arg in uses {
            match arg.split_once('=') {
                Some((job, name)) if !job.is_empty() && is_name(name) => {
                    parsed
                        .uses
                        .entry(job.to_string())
                        .or_default()
                        .insert(name.to_string());
                }
                _ => bail!(
                    "`--uses-pipeline-value {arg}` must be `<job id>=pipeline.<name>` (`build=pipeline.parameters.suite`)"
                ),
            }
        }
        Ok(parsed)
    }

    /// The values `job_id` uses, by name, sorted. A value it uses that wasn't given is an error:
    /// hashing without it could match a pass recorded with any value.
    pub(super) fn used_by(&self, job_id: &str) -> Result<BTreeMap<String, String>> {
        let Some(names) = self.uses.get(job_id) else {
            return Ok(BTreeMap::new());
        };
        names
            .iter()
            .map(|name| match self.values.get(name) {
                Some(value) => Ok((name.clone(), value.clone())),
                None => bail!(
                    "job `{job_id}` uses `{name}`, and no `--pipeline-value {name}=...` gave its value"
                ),
            })
            .collect()
    }
}

fn is_name(name: &str) -> bool {
    name.strip_prefix("pipeline.")
        .is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
}

/// Mixes `used` into `hasher` as its own section: each name, then its value's length and bytes,
/// so no two sets of values feed the hasher the same bytes.
pub(super) fn mix(hasher: &mut Sha256, used: &BTreeMap<String, String>) {
    if used.is_empty() {
        return;
    }
    hasher.update(b"\0pipeline\0");
    for (name, value) in used {
        hasher.update(name.as_bytes());
        hasher.update([0u8]);
        hasher.update((value.len() as u64).to_le_bytes());
        hasher.update(value.as_bytes());
    }
}
