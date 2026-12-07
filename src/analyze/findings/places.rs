//! Where a rule runs: every workflow, job or step (its scope), in document order, each with its
//! facts and a fingerprint that names it without its position, so an unrelated edit (a step
//! added above it) leaves its findings' ids, and the baseline's entries, unchanged.

use crate::analyze::facts::Workflow;
use crate::analyze::positions::Seg;
use crate::analyze::rule::Scope;
use serde_json::Value as Json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// One place: its path in the document, its fingerprint, its job and step, and the facts it
/// binds besides `repo` and `workflow`.
pub struct Place<'a> {
    pub path: Vec<Seg>,
    pub fingerprint: String,
    pub job: Option<&'a str>,
    pub step: Option<&'a Json>,
    pub job_facts: Option<&'a Json>,
}

pub fn places<'a>(scope: Scope, rule: &str, workflow: &'a Workflow) -> Vec<Place<'a>> {
    let mut found = Vec::new();
    if scope == Scope::Workflow {
        found.push(Place {
            path: Vec::new(),
            fingerprint: fingerprint(rule, &[&workflow.file]),
            job: None,
            step: None,
            job_facts: None,
        });
        return found;
    }
    for job in &workflow.jobs {
        let job_path = vec![Seg::Key("jobs".into()), Seg::Key(job.id.clone())];
        if scope == Scope::Job {
            found.push(Place {
                path: job_path,
                fingerprint: fingerprint(rule, &[&workflow.file, &job.id]),
                job: Some(&job.id),
                step: None,
                job_facts: Some(&job.facts),
            });
            continue;
        }
        // A step is named by what it is (its action, a local action's path, or its command)
        // and which occurrence of that it is in the job, never by its index.
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for (index, step) in job.steps.iter().enumerate() {
            let what = step_kind(step);
            let nth = seen.entry(what.clone()).or_default();
            *nth += 1;
            let mut path = job_path.clone();
            path.extend([Seg::Key("steps".into()), Seg::Index(index)]);
            found.push(Place {
                path,
                fingerprint: fingerprint(rule, &[&workflow.file, &job.id, &what, &nth.to_string()]),
                job: Some(&job.id),
                step: Some(step),
                job_facts: Some(&job.facts),
            });
        }
    }
    found
}

/// What a step is: `uses:` without its ref (so pinning it keeps the step's other findings), or
/// a digest of its command.
fn step_kind(step: &Json) -> String {
    let uses = step["uses"].as_str().unwrap_or_default();
    if !uses.is_empty() {
        let name = uses.split_once('@').map_or(uses, |(name, _)| name);
        return format!("uses {name}");
    }
    let run = step["run"].as_str().unwrap_or_default();
    format!("run {}", hex::encode(&Sha256::digest(run.as_bytes())[..8]))
}

/// `rule:` and 16 hex digits of a digest of the parts: shell-safe and free of the repository's
/// text, whatever its file names and job ids hold.
fn fingerprint(rule: &str, parts: &[&str]) -> String {
    let mut digest = Sha256::new();
    for part in parts {
        digest.update(part.as_bytes());
        digest.update([0u8]);
    }
    format!("{rule}:{}", hex::encode(&digest.finalize()[..8]))
}
