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
    /// GitHub: what each job's `runs-on` resolved to (`--runs-on JOB=VALUE`, by config id), for
    /// the jobs that state `runner_platform` (`super::runs_on`).
    runs_on: BTreeMap<String, String>,
    /// CircleCI: the contexts the setup job's plan chose for each job whose contexts depend on
    /// the pipeline (#1119), trusted ones left out, by config id (`super::pipeline_contexts`).
    /// `None` when not given (a local `cigen hash`).
    contexts: Option<BTreeMap<String, Vec<String>>>,
}

pub(super) static NONE: PipelineValues = PipelineValues {
    values: BTreeMap::new(),
    uses: BTreeMap::new(),
    runs_on: BTreeMap::new(),
    contexts: None,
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
                    if parsed.values.contains_key(name) {
                        bail!("`--pipeline-value {name}=...` is given twice: give each value once");
                    }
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

    /// Refuses a use naming a job the config doesn't have: ignoring it would hash that job
    /// without its value, so a pass with one value would skip a run with another. A job is named
    /// by its config id (`build/test`, a cigen `matrix:` job's own id), not the name it runs as.
    /// Adds `--runs-on JOB=VALUE`s: what each job's GitHub `runs-on` resolved to in the run,
    /// by config id. The first `=` ends the id; the value is the rest.
    pub fn with_runs_on(mut self, args: &[String]) -> Result<Self> {
        for arg in args {
            match arg.split_once('=') {
                Some((job, value)) if !job.is_empty() => {
                    if self
                        .runs_on
                        .insert(job.to_string(), value.to_string())
                        .is_some()
                    {
                        bail!("`--runs-on {job}=...` is given twice: give each job's once");
                    }
                }
                _ => bail!(
                    "`--runs-on {}` must be `<job id>=<what its runs-on resolved to>`",
                    arg.lines().next().unwrap_or_default()
                ),
            }
        }
        Ok(self)
    }

    /// Adds the contexts the plan chose for each job (#1119), as the JSON object it writes into
    /// a job's `CIGEN_PIPELINE_CONTEXTS`: `{"lint": ["signing"]}`.
    pub fn with_contexts(mut self, json: &str) -> Result<Self> {
        let contexts: BTreeMap<String, Vec<String>> = serde_json::from_str(json).map_err(|error| {
            anyhow::anyhow!(
                "the pipeline's contexts must be a JSON object of job ids to lists of context names, as cigen's plan writes them (`{{\"lint\": [\"signing\"]}}`): {error}"
            )
        })?;
        self.contexts = Some(contexts);
        Ok(self)
    }

    /// The contexts chosen for `job_id`: `None` when none were given at all, and `Some(None)`
    /// when they were but not for this job.
    pub(super) fn contexts(&self, job_id: &str) -> Option<Option<&[String]>> {
        (self.contexts.as_ref()).map(|contexts| contexts.get(job_id).map(Vec::as_slice))
    }

    /// What `job_id`'s `runs-on` resolved to, if it was given.
    pub(super) fn runs_on(&self, job_id: &str) -> Option<&str> {
        self.runs_on.get(job_id).map(String::as_str)
    }

    pub(crate) fn check_jobs(&self, config: &crate::schema::CigenConfig) -> Result<()> {
        for job in self.uses.keys() {
            if !config.jobs.contains_key(job) {
                bail!(
                    "`--uses-pipeline-value {job}=...` names no job in the config: name a job by its config id (`build/test`, a `matrix:` job's own id), not the name it runs as"
                );
            }
        }
        Ok(())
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

/// `pipeline.` and the rest, with no `=`, whitespace or control character.
fn is_name(name: &str) -> bool {
    name.strip_prefix("pipeline.").is_some_and(|rest| {
        !rest.is_empty()
            && !rest
                .chars()
                .any(|c| c == '=' || c.is_whitespace() || c.is_control())
    })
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
        // Defence in depth: a name holds no control character, so the length prefix already
        // marks where it ends.
        hasher.update([0u8]);
        hasher.update((value.len() as u64).to_le_bytes());
        hasher.update(value.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(used: &[(&str, &str)]) -> Vec<u8> {
        let used = used
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let mut hasher = Sha256::new();
        mix(&mut hasher, &used);
        hasher.finalize().to_vec()
    }

    #[test]
    fn a_value_cant_pass_for_a_name_and_another_value() {
        assert_ne!(
            digest(&[("pipeline.a", "xpipeline.b\0y")]),
            digest(&[("pipeline.a", "x"), ("pipeline.b", "y")])
        );
        assert_ne!(
            digest(&[("pipeline.a", "x\0pipeline.b")]),
            digest(&[("pipeline.a", "x"), ("pipeline.b", "")])
        );
    }

    #[test]
    fn names_hold_no_equals_sign_whitespace_or_control_character() {
        for name in [
            "pipeline.a=b",
            "pipeline.a b",
            "pipeline.a\nb",
            "pipeline.a\u{1}b",
            "pipeline.",
            "a.b",
        ] {
            assert!(!is_name(name), "{name:?}");
        }
        assert!(is_name("pipeline.parameters.suite-1"));
        assert!(PipelineValues::parse(&[], &["build=pipeline.a=b".into()]).is_err());
    }

    #[test]
    fn a_value_given_twice_is_an_error() {
        let twice = ["pipeline.a=1".to_string(), "pipeline.a=1".to_string()];
        assert!(PipelineValues::parse(&twice, &[]).is_err());
    }
}
