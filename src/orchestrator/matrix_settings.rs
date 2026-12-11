//! Applies a matrix's `settings:` to each instance it generates: an entry's `run_if_flag` becomes
//! the instance's, and its `circleci:` keys go over the job's own. The instance's name and hash
//! come from the job and its entry as always, so an instance a flag lets in on one pipeline
//! hashes the same on every pipeline, and a pass recorded on one is reused on the next.

use crate::schema::{EntrySettings, Job, describe_row};
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet};

/// Gives `job`, the instance with `values`, the settings of every entry that applies to it. Two
/// entries can't both set its `run_if_flag`, or the same `circleci` key, and an entry can't set
/// `run_if_flag` on a job that has its own.
pub fn apply(
    job_id: &str,
    job: &mut Job,
    settings: &[EntrySettings],
    values: &BTreeMap<String, String>,
) -> Result<()> {
    let mut flagged_by: Option<&EntrySettings> = None;
    let mut set_keys: BTreeMap<String, &EntrySettings> = BTreeMap::new();
    for entry in settings.iter().filter(|entry| entry.applies_to(values)) {
        if !entry.run_if_flag.is_empty() {
            if let Some(first) = flagged_by {
                bail!(
                    "job `{job_id}`: the `settings` entries for {} and {} both set `run_if_flag` on one instance: list the flags in one entry",
                    describe_row(&first.matches),
                    describe_row(&entry.matches)
                );
            }
            if !job.run_if_flag.is_empty() {
                bail!(
                    "job `{job_id}` has a `run_if_flag` of its own, and its matrix's `settings` entry for {} sets another: give each instance its flags in `settings` instead",
                    describe_row(&entry.matches)
                );
            }
            flagged_by = Some(entry);
        }
        let Some(circleci) = &entry.circleci else {
            continue;
        };
        let target = job.circleci.get_or_insert_with(Default::default);
        for (key, value) in circleci {
            let name = key.as_str().unwrap_or_default().to_string();
            if let Some(first) = set_keys.insert(name.clone(), entry) {
                bail!(
                    "job `{job_id}`: the `settings` entries for {} and {} both set `circleci: {{ {name} }}` on one instance",
                    describe_row(&first.matches),
                    describe_row(&entry.matches)
                );
            }
            target.insert(key.clone(), value.clone());
        }
    }
    if let Some(entry) = flagged_by {
        job.run_if_flag = entry.run_if_flag.clone();
    }
    Ok(())
}

/// Every flag a job's matrix `settings` name, for the checks on flags.
pub fn flags(job: &Job) -> BTreeSet<&str> {
    job.matrix
        .iter()
        .flat_map(|matrix| matrix.settings())
        .flat_map(|entry| entry.run_if_flag.iter().map(String::as_str))
        .collect()
}
