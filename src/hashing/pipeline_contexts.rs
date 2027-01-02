//! A CircleCI job whose contexts depend on the pipeline (#1119): the contexts the setup job's
//! plan chose for it, trusted ones left out, go into its digest, and through it into the digest
//! of every job that needs it. A pass recorded with a context then never skips the job in a
//! pipeline without it. The plan hands its own hashing and the job's hash step the same list
//! (`CIGEN_PIPELINE_CONTEXTS`, written into the job's environment). Without the list (a local
//! `cigen hash`, `cigen explain`), a marker goes in, so no hash computed without it matches one
//! computed with it.

use crate::schema::Job;
use anyhow::{Result, bail};
use sha2::{Digest, Sha256};

/// Mixes the contexts chosen for `job_id` into its digest, and says what it mixed. `given` is
/// what [`super::PipelineValues::contexts`] holds. A list that names a context the job can't
/// take in some pipelines, or a trusted one, is refused: the list came from somewhere else.
pub(super) fn mix(
    hasher: &mut Sha256,
    job_id: &str,
    job: &Job,
    given: Option<Option<&[String]>>,
) -> Result<String> {
    hasher.update(b"\0pipeline-contexts\0");
    let Some(given) = given else {
        hasher.update(b"unknown");
        return Ok(
            "a marker for its contexts, which only the setup job's plan chooses (`--pipeline-contexts-env`)"
                .to_string(),
        );
    };
    let Some(chosen) = given else {
        bail!(
            "job `{job_id}`'s contexts depend on the pipeline, and the plan's list (`CIGEN_PIPELINE_CONTEXTS`) has none for it: regenerate the config (`cigen generate`)"
        );
    };
    for name in chosen {
        if !job
            .pipeline_contexts
            .iter()
            .any(|context| &context.name == name && context.trust.is_none())
        {
            bail!(
                "the plan's list (`CIGEN_PIPELINE_CONTEXTS`) gives job `{job_id}` the context `{name}`, which isn't one of its untrusted contexts with `when:`: regenerate the config (`cigen generate`)"
            );
        }
    }
    let mut sorted: Vec<&str> = chosen.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.dedup();
    hasher.update(b"chosen\0");
    hasher.update(serde_json::to_string(&sorted)?.as_bytes());
    Ok(match sorted.is_empty() {
        true => {
            "the contexts chosen for this pipeline (none of its contexts with `when:`)".to_string()
        }
        false => format!(
            "the contexts chosen for this pipeline ({})",
            sorted.join(", ")
        ),
    })
}
