//! A job that runs GitHub's own matrix (`github: { strategy: { matrix } }`) runs once per entry,
//! with the same definition each time. Its generated hash step passes the entry
//! (`${{ toJSON(matrix) }}`) to `cigen hash --matrix`, and the entry goes into the job's hash, so
//! each entry has its own hash, skip key and pass marker. Otherwise an entry that failed could
//! reuse the pass of one that succeeded.
//!
//! A cigen `matrix:` job is generated as one job per entry, each with the entry's values in its
//! steps and modules. Its hash step passes that entry too, and the job is hashed as that instance
//! runs it, so changing one entry leaves the other entries' hashes as they were.

use crate::orchestrator::{job_instances, matrix::describe};
use crate::schema::CigenConfig;
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// `config` with the cigen `matrix:` job `job_id` replaced by its instance for `entry` (JSON).
pub(super) fn instance_config(
    config: &CigenConfig,
    job_id: &str,
    entry: &str,
) -> Result<CigenConfig> {
    let values: BTreeMap<String, String> = serde_json::from_str(entry).with_context(|| {
        format!("`--matrix` must be an entry of job `{job_id}`'s `matrix:` as a JSON object of strings, got `{entry}`")
    })?;
    let instances = job_instances(config, job_id)?;
    let Some(instance) = instances
        .iter()
        .find(|instance| instance.matrix_values == values)
    else {
        let entries: Vec<String> = instances
            .iter()
            .map(|instance| describe(&instance.matrix_values))
            .collect();
        bail!(
            "`--matrix {entry}` isn't an entry of job `{job_id}`'s `matrix:`; its entries are {}",
            entries.join(", ")
        );
    };
    let mut config = config.clone();
    config.jobs.insert(job_id.to_string(), instance.job.clone());
    Ok(config)
}

/// `digest` with the matrix entry mixed in. The entry is JSON, compared with its keys sorted, so
/// the same entry gives the same hash however GitHub orders it.
pub(super) fn with_matrix_entry(digest: &[u8], entry: &str) -> Result<Vec<u8>> {
    let value: serde_json::Value = serde_json::from_str(entry).with_context(|| {
        format!(
            "`--matrix` must be the job's matrix entry as JSON (`${{{{ toJSON(matrix) }}}}`), got `{entry}`"
        )
    })?;
    let canonical = crate::inputs::canonical_json(&value)?;
    let mut hasher = Sha256::new();
    hasher.update(digest);
    hasher.update(b"\0matrix\0");
    hasher.update(canonical.as_bytes());
    Ok(hasher.finalize().to_vec())
}

#[cfg(test)]
mod tests {
    use super::with_matrix_entry;

    #[test]
    fn each_entry_has_its_own_hash() {
        let stable = with_matrix_entry(b"job", r#"{"rust": "stable", "os": "ubuntu-latest"}"#);
        let nightly = with_matrix_entry(b"job", r#"{"rust": "nightly", "os": "ubuntu-latest"}"#);
        assert_ne!(stable.unwrap(), nightly.unwrap());
    }

    #[test]
    fn key_order_doesnt_matter() {
        let one = with_matrix_entry(b"job", "{\n  \"rust\": \"stable\",\n  \"os\": \"x\"\n}");
        let other = with_matrix_entry(b"job", r#"{"os":"x","rust":"stable"}"#);
        assert_eq!(one.unwrap(), other.unwrap());
    }

    #[test]
    fn the_entry_changes_the_job_hash() {
        assert_ne!(
            with_matrix_entry(b"job", "null").unwrap(),
            b"job".to_vec(),
            "an entry is mixed in, never ignored"
        );
    }

    #[test]
    fn an_entry_that_isnt_json_is_an_error() {
        let error = with_matrix_entry(b"job", "stable").unwrap_err().to_string();
        assert!(error.contains("toJSON(matrix)"), "{error}");
    }
}
