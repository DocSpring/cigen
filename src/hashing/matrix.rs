//! A job that runs GitHub's own matrix (`github: { strategy: { matrix } }`) runs once per entry,
//! with the same definition each time. Its generated hash step passes the entry
//! (`${{ toJSON(matrix) }}`) to `cigen hash --matrix`, and the entry goes into the job's hash, so
//! each entry has its own hash, skip key and pass marker. Otherwise an entry that failed could
//! reuse the pass of one that succeeded.
//!
//! A cigen `matrix:` job is generated as one job per entry, each with the entry's values in its
//! steps and modules. Its hash step passes that entry too, and the job is hashed as that instance
//! runs it, so changing one entry leaves the other entries' hashes as they were. A job that
//! needs it hashes every instance the same way, so it reruns when any one of them does; a job
//! that waits for only some instances (`needs: ['build-${{ matrix.arch }}']`) hashes those.

use crate::orchestrator::{ConcreteJob, job_instances, matrix::describe};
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
    Ok(with_instance(config, job_id, instance))
}

/// `config` with `job_id` replaced by `instance`, which knows its generated name.
fn with_instance(config: &CigenConfig, job_id: &str, instance: &ConcreteJob) -> CigenConfig {
    let mut config = config.clone();
    let mut job = instance.job.clone();
    job.matrix_instance = Some(instance.instance_id.clone());
    let source = &config.jobs[job_id];
    job.matrix_source = Some(Box::new(
        source.matrix_source.as_deref().unwrap_or(source).clone(),
    ));
    config.jobs.insert(job_id.to_string(), job);
    config
}

/// The digest of a cigen `matrix:` job that another job needs. Each instance is hashed as its
/// own hash step hashes it (`hash`, on the config with that instance in place, then its entry
/// mixed in), and the instance hashes are folded in by instance name. A change that reruns any
/// one instance changes this digest, so the jobs that need it rerun too.
pub(super) fn instances_digest(
    config: &CigenConfig,
    job_id: &str,
    mut hash: impl FnMut(&CigenConfig) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let mut instances = job_instances(config, job_id)?;
    instances.sort_by(|a, b| a.instance_id.cmp(&b.instance_id));
    let mut hasher = Sha256::new();
    for instance in instances {
        let entry = serde_json::to_string(&instance.matrix_values)?;
        let digest = hash(&with_instance(config, job_id, &instance))
            .with_context(|| format!("job `{}`", instance.instance_id))?;
        hasher.update(instance.instance_id.as_bytes());
        hasher.update([0u8]);
        hasher.update(with_matrix_entry(&digest, &entry)?);
    }
    Ok(hasher.finalize().to_vec())
}

/// The digest of one instance of a cigen `matrix:` job, by the name it's generated as
/// (`build-amd64`), for a job that waits for it alone: hashed as that instance's own hash step
/// hashes it, as `instances_digest` hashes each instance. `hash` gets the config with the
/// instance in place and the instance's job id.
pub(super) fn instance_digest(
    config: &CigenConfig,
    instance_name: &str,
    hash: impl FnOnce(&CigenConfig, &str) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    for (job_id, job) in &config.jobs {
        if job.matrix.is_none() && job.matrix_source.is_none() {
            continue;
        }
        let instances = job_instances(config, job_id)?;
        if let Some(instance) = instances
            .iter()
            .find(|instance| instance.instance_id == instance_name)
        {
            let entry = serde_json::to_string(&instance.matrix_values)?;
            let digest = hash(&with_instance(config, job_id, instance), job_id)
                .with_context(|| format!("job `{instance_name}`"))?;
            return with_matrix_entry(&digest, &entry);
        }
    }
    bail!("`{instance_name}` is neither a job nor an instance of a `matrix:` job")
}

/// The hash of a GitHub matrix job as one unit, all its entries together: `digest` (the job,
/// its `strategy` block as written and its needs) marked as a unit, so it never equals the hash
/// of any one entry, or of a job with the same digest and no matrix. The planner looks the
/// matrix's pass up under it, and the gate records it only when every entry succeeded.
pub fn unit_hash(digest: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(digest);
    hasher.update(b"\0matrix-unit\0");
    hasher.finalize().to_vec()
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
