//! Whether two build jobs in different workflows are the same build (#868), so both may push one
//! image: each workflow then builds, or finds, the image its own jobs run in. The same means the
//! whole job, as expanded: everything but its id, its workflow and where its settings came from,
//! with the jobs it names (`needs`, `after`, its image's `built_by`) the same build in turn. Any
//! other difference would push two images under one name, and a job that runs in it could skip
//! on a pass made with the other.

use crate::schema::{CigenConfig, Job};
use std::collections::{BTreeMap, BTreeSet};

/// Each job's definition for comparing, and the jobs it names, taken before `resolve` adds the
/// build's variables to the jobs' `env`.
pub(super) struct Definitions {
    jobs: BTreeMap<String, (serde_json::Value, Vec<Vec<String>>)>,
}

impl Definitions {
    /// `built_by` names each job's image's build job, by job id.
    pub fn new(config: &CigenConfig, built_by: &BTreeMap<String, String>) -> Self {
        let jobs = (config.jobs.iter())
            .map(|(id, job)| {
                let names = vec![
                    job.needs.clone(),
                    job.after.clone(),
                    job.after_all_added.clone(),
                    built_by.get(id).cloned().into_iter().collect(),
                ];
                (id.clone(), (definition(job), names))
            })
            .collect();
        Self { jobs }
    }

    /// Whether jobs `a` and `b` are the same build.
    pub fn same(&self, a: &str, b: &str) -> bool {
        self.same_within(a, b, &mut BTreeSet::new())
    }

    fn same_within(&self, a: &str, b: &str, seen: &mut BTreeSet<(String, String)>) -> bool {
        if a == b || !seen.insert((a.to_string(), b.to_string())) {
            return true;
        }
        let (Some((a_definition, a_names)), Some((b_definition, b_names))) =
            (self.jobs.get(a), self.jobs.get(b))
        else {
            return false;
        };
        a_definition == b_definition
            && a_names.len() == b_names.len()
            && a_names.iter().zip(b_names).all(|(a_list, b_list)| {
                a_list.len() == b_list.len()
                    && (a_list.iter().zip(b_list)).all(|(a, b)| self.same_within(a, b, seen))
            })
    }
}

/// `job` as compared: every key it was written with, and what the loader set that changes what
/// it runs, without its id, its workflow, where its settings came from, and the jobs it names.
fn definition(job: &Job) -> serde_json::Value {
    let mut value = serde_json::to_value(job).unwrap_or(serde_json::Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.remove("needs");
        object.remove("after");
        object.insert(
            "loaded".into(),
            serde_json::json!({
                "after_finished": job.after_finished,
                "image_credentials": job.image_credentials.as_ref().map(|credentials| format!("{credentials:?}")),
                "image_written": job.image_written,
                "toolchains_from": job.toolchains_from,
                "stage": job.stage,
                "floats_rust": job.floats_rust,
                "module_steps": job.module_steps,
                "module_github_keys": job.module_github_keys,
                "matrix_entry": job.matrix_entry,
                "matrix_instance": job.matrix_instance,
            }),
        );
    }
    value
}
