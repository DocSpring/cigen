//! What's checked once the config is loaded and its jobs are named as they're generated: a job
//! that runs in an image built for another architecture, and the build job's generated name.

use super::BUILT_BY_VAR;
use super::tag::arch;
use crate::schema::{CigenConfig, Job};

/// The warning's code for a job that runs in an image built for another architecture.
pub const OTHER_ARCH: &str = "built_image_other_arch";

/// Warnings, as `(code, message)`: a job that runs in an image its build job made on another
/// architecture (an Arm job in an amd64 build's image), which fails or runs emulated.
pub fn warnings(config: &CigenConfig) -> Vec<(&'static str, String)> {
    let mut warnings = Vec::new();
    for (id, job) in &config.jobs {
        let Some(build) = job
            .image_built_by
            .as_ref()
            .and_then(|build| config.jobs.get(build))
        else {
            continue;
        };
        let (built, runs) = (arch(build), arch(job));
        if built != runs {
            let build_id = job.image_built_by.as_deref().unwrap_or_default();
            warnings.push((
                OTHER_ARCH,
                format!(
                    "job `{id}` runs on {runs} in the image `{build_id}` builds on {built}: give it a build job on {runs}, or the same resource class as `{build_id}`"
                ),
            ));
        }
    }
    warnings
}

/// Points each job that runs in a built image at the build job's generated name, in `jobs` keyed
/// by those names (`orchestrator::expand_instances`): loading names the build job by config id,
/// and the setup job's plan finds it under the name it's generated as (`images/base` runs as
/// `base`). A build job has no matrix, so it has one name.
pub fn use_generated_names(jobs: &mut std::collections::BTreeMap<String, Job>) {
    let generated: std::collections::BTreeMap<String, String> = jobs
        .iter()
        .filter(|(_, job)| job.image_output.is_some())
        .filter_map(|(name, job)| Some((job.config_id.clone()?, name.clone())))
        .collect();
    for job in jobs.values_mut() {
        if let Some(name) = job
            .env
            .get(BUILT_BY_VAR)
            .and_then(|id| generated.get(id))
            .cloned()
        {
            job.env.insert(BUILT_BY_VAR.to_string(), name);
        }
    }
}
