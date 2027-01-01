//! Names for the jobs a `matrix` expands into. A name has to be a valid job id for every
//! provider: GitHub allows letters, digits, `-` and `_` (starting with a letter or `_`), and
//! CircleCI wants a letter first. So each other character becomes `_` (`1.90` → `1_90`), and a
//! name that doesn't start with a letter is an error.

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The longest job id GitHub takes: it refuses the whole workflow file over an id of 100
/// characters or more.
pub const LONGEST_JOB_ID: usize = 99;

/// How long a shortened instance name is: short enough that a job cigen makes from it
/// (`cigen_skipped_<name>`, a when_skipped stand-in) is still under GitHub's limit.
const SHORTENED: usize = 85;

/// How many hex digits of the full name's hash end a shortened one.
const HASH_DIGITS: usize = 10;

/// `name`, cleaned, when it fits GitHub's limit. A longer one (a matrix row with many long values)
/// becomes its first characters, `-` and a hash of the whole name, 85 characters at most: the
/// same name always gives the same id, and two names that differ give different ones. Every
/// instance name passes through here once (`job_instances`), so `needs:`, outputs and pass
/// records all read the same id.
pub(crate) fn fit(name: &str) -> String {
    if name.len() <= LONGEST_JOB_ID {
        return name.to_string();
    }
    let hash = hex::encode(Sha256::digest(name.as_bytes()));
    let prefix = name[..SHORTENED - HASH_DIGITS - 1].trim_end_matches(['-', '_']);
    format!("{prefix}-{}", &hash[..HASH_DIGITS])
}

/// `name` with every character neither provider allows replaced by `_`.
pub(super) fn provider_job_name(job_id: &str, name: &str) -> Result<String> {
    let cleaned = clean(name);
    if !cleaned.starts_with(|c: char| c.is_ascii_alphabetic()) {
        bail!(
            "job `{job_id}` gives a job named `{name}`, which doesn't start with a letter. Both \
             GitHub and CircleCI need a job name to start with one: rename the job, or change \
             `job_name` or `stage` in its matrix."
        );
    }
    Ok(cleaned)
}

/// `name` with every character a job name can't hold replaced by `_`, as instance names are:
/// `build-3.2` is generated as `build-3_2`.
pub(crate) fn clean(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Fails when two matrix combinations get the same job name.
pub(super) fn check_unique(
    seen: &mut BTreeMap<String, (String, BTreeMap<String, String>)>,
    instance_id: &str,
    job_id: &str,
    values: &BTreeMap<String, String>,
) -> Result<()> {
    if let Some((other_job, other_values)) = seen.get(instance_id) {
        bail!(
            "two jobs would both be named `{instance_id}`: `{other_job}` with {} and `{job_id}` \
             with {}. Job names keep only letters, digits, `-` and `_`. Make the values differ \
             in those, or set `job_name_suffix` in the matrix.",
            describe(other_values),
            describe(values)
        );
    }
    seen.insert(
        instance_id.to_string(),
        (job_id.to_string(), values.clone()),
    );
    Ok(())
}

fn describe(values: &BTreeMap<String, String>) -> String {
    if values.is_empty() {
        return "no matrix values".to_string();
    }
    let parts: Vec<String> = values.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    format!("{{ {} }}", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_too_long_for_github_is_shortened_the_same_way_each_time() {
        let short = "test-core-aarch64-linux-android";
        assert_eq!(fit(short), short);
        assert_eq!(fit(&"a".repeat(LONGEST_JOB_ID)), "a".repeat(LONGEST_JOB_ID));

        let long = "test-core---no-default-features-aarch64-linux-android-build_--lib_--bins_--tests-\
                    check-cross-false-ubuntu-latest";
        let fitted = fit(long);
        assert_eq!(fitted, fit(long));
        assert!(fitted.len() <= SHORTENED, "{fitted}");
        assert!(fitted.starts_with("test-core---no-default-features-aarch64-linux-android-"));
        assert_eq!(clean(&fitted), fitted);

        // Two names that differ only past the prefix still get different ids.
        let other = long.replace("ubuntu-latest", "ubuntu-24_04");
        assert_ne!(fit(&other), fitted);
        // The prefix never ends in `-` or `_` before the hash's own `-`.
        let dashes = format!("{}{}", "a".repeat(73), "-".repeat(40));
        assert!(!fit(&dashes).contains("--"), "{}", fit(&dashes));
    }

    #[test]
    fn characters_neither_provider_allows_become_underscores() {
        assert_eq!(provider_job_name("test", "test-1.90").unwrap(), "test-1_90");
        assert_eq!(
            provider_job_name("test", "test-ubuntu 24.04/arm").unwrap(),
            "test-ubuntu_24_04_arm"
        );
        assert!(provider_job_name("test", "9lives").is_err());
        assert!(provider_job_name("test", "_private").is_err());
    }
}
