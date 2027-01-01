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
    jobs: BTreeMap<String, (Option<serde_json::Value>, Vec<Vec<String>>)>,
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
                    job.placed_needs.clone().unwrap_or_default(),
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
        // A definition that couldn't be serialized is never the same build.
        a_definition.is_some()
            && a_definition == b_definition
            && a_names.len() == b_names.len()
            && a_names.iter().zip(b_names).all(|(a_list, b_list)| {
                a_list.len() == b_list.len()
                    && (a_list.iter().zip(b_list)).all(|(a, b)| self.same_within(a, b, seen))
            })
    }
}

/// `job` as compared: every field that changes what it runs or pushes, by name, so a field added
/// to `Job` doesn't compile here until it's counted or left out with a reason. `None` when a field
/// can't be serialized, which is never the same build.
fn definition(job: &Job) -> Option<serde_json::Value> {
    let Job {
        // Compared through the jobs they name (`Definitions::new`).
        needs: _,
        after: _,
        after_all_added: _,
        image_built_by: _,
        placed_needs: _,
        // The job's id and workflow, which may differ.
        config_id: _,
        workflow: _,
        // Where its settings came from: the template or command that wrote them.
        template_origins: _,
        step_sources: _,
        // Set by `generate` after loading, as a digest of the definition compared here.
        definition_digest: _,
        // Only silences a warning about a job without `inputs`: nothing it runs changes.
        skip_false: _,
        after_all,
        after_finished,
        gates,
        run_if_flag,
        triggers,
        pipeline_contexts,
        changed_from_main,
        matrix,
        modules,
        toolchains,
        services,
        env,
        checkout,
        steps,
        inputs,
        image,
        image_output,
        image_credentials,
        runner_platform,
        artifacts,
        always_run,
        strict_inputs,
        runner_speedups,
        local_clone,
        trust_inputs,
        label_env,
        skip,
        when_skipped,
        extends,
        github,
        circleci,
        toolchains_from,
        image_written,
        stage,
        modules_digest,
        floats_rust,
        module_steps,
        module_github_keys,
        matrix_entry,
        matrix_instance,
        matrix_source,
        placements,
        when_placed,
        placed,
        placement_digests,
    } = job;
    // Modules are expanded at generation, after this runs, so `modules` (each module's settings as
    // written) decides it: a module's definition is the project's, and what else its expansion
    // reads is in the job. `modules_digest` counts too, for a caller that runs after expansion.
    let mut fields = serde_json::Map::new();
    macro_rules! count {
        ($($field:ident),* $(,)?) => {
            $(fields.insert(stringify!($field).into(), serde_json::to_value($field).ok()?);)*
        };
    }
    count!(
        after_all,
        after_finished,
        gates,
        run_if_flag,
        triggers,
        pipeline_contexts,
        changed_from_main,
        matrix,
        modules,
        toolchains,
        services,
        env,
        checkout,
        steps,
        inputs,
        image,
        image_output,
        runner_platform,
        artifacts,
        always_run,
        strict_inputs,
        runner_speedups,
        local_clone,
        trust_inputs,
        label_env,
        skip,
        when_skipped,
        extends,
        github,
        circleci,
        toolchains_from,
        image_written,
        stage,
        modules_digest,
        floats_rust,
        module_steps,
        module_github_keys,
        matrix_entry,
        matrix_instance,
        placements,
        when_placed,
        placed,
        placement_digests,
    );
    // Neither serializes: the login by its fields, the matrix job by its definition.
    fields.insert(
        "image_credentials".into(),
        format!("{image_credentials:?}").into(),
    );
    let source = match matrix_source {
        Some(source) => Some(definition(source)?),
        None => None,
    };
    fields.insert("matrix_source".into(), source.into());
    Some(serde_json::Value::Object(fields))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definitions(a: Option<serde_json::Value>, b: Option<serde_json::Value>) -> Definitions {
        let jobs = [("a", a), ("b", b)]
            .into_iter()
            .map(|(id, definition)| (id.to_string(), (definition, vec![Vec::new(); 5])))
            .collect();
        Definitions { jobs }
    }

    #[test]
    fn two_definitions_that_failed_to_serialize_are_not_the_same_build() {
        assert!(!definitions(None, None).same("a", "b"));
        assert!(!definitions(Some(1.into()), None).same("a", "b"));
        assert!(definitions(Some(1.into()), Some(1.into())).same("a", "b"));
    }
}
