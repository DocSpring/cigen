//! Names for the jobs a `matrix` expands into. A name has to be a valid job id for every
//! provider: GitHub allows letters, digits, `-` and `_` (starting with a letter or `_`), and
//! CircleCI wants a letter first. So each other character becomes `_` (`1.90` → `1_90`), and a
//! name that doesn't start with a letter is an error.

use anyhow::{Result, bail};
use std::collections::BTreeMap;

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
pub(super) fn clean(name: &str) -> String {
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
