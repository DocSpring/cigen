//! The jobs a job `needs`, hashed into it. A job usually uses what the jobs before it made (an
//! artifact, an output), so a change that makes one of them run must make it run too: its hash
//! ends with the whole hash of every job it needs, which covers theirs in turn.

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Adds the digest of each job `job_id` needs to `hasher`, in a fixed order. `digest_of`
/// computes a job's whole digest.
pub(super) fn hash_needs(
    job_id: &str,
    needs: &[String],
    hasher: &mut Sha256,
    digest_of: &mut dyn FnMut(&str) -> Result<Vec<u8>>,
) -> Result<()> {
    let ordered: BTreeSet<&String> = needs.iter().collect();
    for need in ordered {
        let digest = digest_of(need).map_err(|error| {
            error.context(format!("hashing job `{need}`, which job `{job_id}` needs"))
        })?;
        hasher.update(b"\0needs\0");
        hasher.update(need.as_bytes());
        hasher.update([0u8]);
        hasher.update(&digest);
    }
    Ok(())
}

/// The loader rejects cycles in `needs`; this keeps a bug there from recursing forever.
pub(super) fn check_chain(chain: &[String], job_id: &str) -> Result<()> {
    if chain.iter().any(|job| job == job_id) {
        bail!(
            "job `{job_id}` needs itself: {} -> {job_id}",
            chain.join(" -> ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_in_its_own_chain_is_a_cycle() {
        let chain = vec!["test".to_string(), "build".to_string()];
        let error = check_chain(&chain, "test").unwrap_err().to_string();
        assert_eq!(error, "job `test` needs itself: test -> build -> test");
        assert!(check_chain(&chain, "lint").is_ok());
    }
}
