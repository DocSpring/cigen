//! Jobs replay leaves out of its counts: those whose GitHub `if:` doesn't hold on every push to
//! the replayed branch, and the jobs that need them. A cigen `matrix:` job's `if:` is read per
//! instance, after its values are filled in (`'mac' == 'linux'` is false on every push).
//!
//! A job left out runs on a push rarely if ever, and CI records a pass only when a job runs and
//! passes, so replay takes it as never running: it never has a pass, and under `skip: planner`
//! the planner (which reads only the status functions in a job's `if:`) runs it, and so the
//! jobs it needs, on every push. That errs towards counting runs where an `if:` replay can't
//! decide often holds.

use crate::schema::{CigenConfig, Job};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// The jobs left out, with why: whole jobs by config id, and instances of a cigen `matrix:`
/// job left out on their own by the name they're generated as.
#[derive(Debug, Default)]
pub struct LeftOut {
    pub jobs: BTreeMap<String, String>,
    pub instances: BTreeMap<String, String>,
}

/// The jobs and instances left out on a push to `branch`.
pub fn left_out(config: &CigenConfig, branch: Option<&str>) -> LeftOut {
    let mut out = LeftOut::default();
    // A job some of whose instances are left out, by config id, with one such instance.
    let mut partly: BTreeMap<String, String> = BTreeMap::new();
    for (id, job) in &config.jobs {
        let instances = match job.matrix {
            Some(_) => super::runs::instances(config, id).ok(),
            None => None,
        };
        let Some(instances) = instances else {
            if let Some(reason) = reason(job, branch) {
                out.jobs.insert(id.clone(), reason);
            }
            continue;
        };
        let reasons: Vec<(String, String)> = instances
            .iter()
            .filter_map(|instance| Some((instance.name.clone(), reason(&instance.job, branch)?)))
            .collect();
        if !reasons.is_empty() && reasons.len() == instances.len() {
            out.jobs.insert(id.clone(), reasons[0].1.clone());
        } else if let Some((name, _)) = reasons.first() {
            partly.insert(id.clone(), name.clone());
            out.instances.extend(reasons);
        }
    }
    let needs = generated_needs(config);
    loop {
        let more: Vec<(String, String)> = config
            .jobs
            .keys()
            .filter(|id| !out.jobs.contains_key(*id))
            .filter_map(|id| {
                let need = needs.get(id)?.iter().find_map(|need| {
                    if out.jobs.contains_key(need) {
                        Some(need.clone())
                    } else {
                        partly.get(need).cloned()
                    }
                })?;
                Some((id.clone(), format!("it needs `{need}`, which is left out")))
            })
            .collect();
        if more.is_empty() {
            return out;
        }
        out.jobs.extend(more);
    }
}

/// Why `job` is left out for its `if:`, if it is.
fn reason(job: &Job, branch: Option<&str>) -> Option<String> {
    let condition = job.github.as_ref()?.get("if")?;
    let text = match condition {
        Value::String(text) => text.clone(),
        other => serde_yaml::to_string(other)
            .unwrap_or_default()
            .trim()
            .to_string(),
    };
    match super::push_condition::on_push(&text, branch) {
        Some(true) => None,
        Some(false) => Some(format!("its `if: {text}` is false on a push")),
        None => Some(format!(
            "its `if: {text}` may not hold on a push, so it's taken as never running"
        )),
    }
}

/// Every job's needs as generated, a stage's included; as written if the job graph doesn't
/// build (generating fails then too).
fn generated_needs(config: &CigenConfig) -> BTreeMap<String, Vec<String>> {
    match crate::orchestrator::generated_needs(config) {
        Ok(needs) => needs
            .into_iter()
            .map(|(id, needs)| (id, needs.into_iter().collect()))
            .collect(),
        Err(_) => config
            .jobs
            .iter()
            .map(|(id, job)| (id.clone(), job.needs.clone()))
            .collect(),
    }
}
