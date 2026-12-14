//! Warnings for `artifacts:` that CircleCI hands to no job, as GitHub gives
//! (`GITHUB_ARTIFACTS_HANDED_TO_NO_JOB`). A producer hands its outputs on only when it saves
//! them (`outputs::saves_outputs`), and a job that needs it takes them only in a Docker image on
//! CircleCI's cloud, over a direct `needs` edge. Outside those, the job's steps run without the
//! files, and the producer runs whenever the job does. `cigen plan --circleci-continue` must
//! never be given `--restores` for such an edge.

use crate::context::CircleciContext;
use crate::outputs::{runs_in_cloud_docker, saves_outputs};
use anyhow::Result;
use cigen::plugin::protocol::{Diagnostic, JobDefinition, diagnostic};

pub(crate) const CODE: &str = "CIRCLECI_ARTIFACTS_HANDED_TO_NO_JOB";

/// One warning per job with `artifacts:` that saves none, per job that needs one that does but
/// can't take its outputs, and per job that reaches one through an approval job.
pub(crate) fn warnings(context: &CircleciContext) -> Result<Vec<Diagnostic>> {
    let mut warnings = Vec::new();
    for job in &context.schema.jobs {
        if !job.artifacts.is_empty() && !saves_outputs(job, context)? {
            let reason = why_none_saved(job, context)?;
            warnings.push(warning(
                &job.id,
                format!(
                    "job `{}` lists `artifacts:`, but {reason}, so cigen hands its outputs to no job: a job that needs it runs without them",
                    job.id
                ),
                "run the job in a Docker image on CircleCI's cloud, with no `parallelism`, or drop `artifacts:`",
            ));
        }
        if crate::main_config::is_approval(job) {
            continue;
        }
        for need in job.needs.iter().filter(|need| !job.after.contains(need)) {
            let Some(producer) = find(context, need) else {
                continue;
            };
            if crate::main_config::is_approval(producer) {
                for (approval, producer) in through_approvals(context, producer)? {
                    // A job that also needs the producer itself takes its outputs directly;
                    // an `after:` edge to it hands nothing on.
                    if job.needs.contains(&producer.id) && !job.after.contains(&producer.id) {
                        continue;
                    }
                    warnings.push(warning(
                        &job.id,
                        format!(
                            "job `{}` reaches `{}`, which lists `artifacts:`, through approval job `{approval}`, so it runs without `{}`'s outputs",
                            job.id, producer.id, producer.id
                        ),
                        "list the producer in the job's own `needs` beside the approval job",
                    ));
                }
            } else if saves_outputs(producer, context)? && !runs_in_cloud_docker(job) {
                warnings.push(warning(
                    &job.id,
                    format!(
                        "job `{}` needs `{need}`, which lists `artifacts:`, but it doesn't run in a Docker image on CircleCI's cloud, so it runs without `{need}`'s outputs, and `{need}` runs whenever it does",
                        job.id
                    ),
                    "run the job in a Docker image on CircleCI's cloud, not on a machine, macOS, Windows or self-hosted executor",
                ));
            }
        }
    }
    Ok(warnings)
}

fn find<'a>(context: &'a CircleciContext, id: &str) -> Option<&'a JobDefinition> {
    context.schema.jobs.iter().find(|job| job.id == id)
}

/// The producers that save outputs behind approval job `approval`, through any chain of
/// approval jobs, each with the approval job it sits behind.
fn through_approvals<'a>(
    context: &'a CircleciContext,
    approval: &'a JobDefinition,
) -> Result<Vec<(&'a str, &'a JobDefinition)>> {
    let mut found = Vec::new();
    let mut queue = vec![approval];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(gate) = queue.pop() {
        if !seen.insert(gate.id.as_str()) {
            continue;
        }
        for need in &gate.needs {
            let Some(upstream) = find(context, need) else {
                continue;
            };
            if crate::main_config::is_approval(upstream) {
                queue.push(upstream);
            } else if saves_outputs(upstream, context)? {
                found.push((gate.id.as_str(), upstream));
            }
        }
    }
    Ok(found)
}

/// Why `job`, which lists `artifacts:`, saves no outputs.
fn why_none_saved(job: &JobDefinition, context: &CircleciContext) -> Result<String> {
    Ok(if !runs_in_cloud_docker(job) {
        "it doesn't run in a Docker image on CircleCI's cloud".to_string()
    } else if !crate::passes::is_planned(job, context) {
        "the setup job doesn't plan it, so it records no pass".to_string()
    } else if crate::passes::parallelism(job)? > 1 {
        "it has `parallelism`, so no container records the job's pass".to_string()
    } else {
        "it records no pass of its own".to_string()
    })
}

fn warning(job: &str, message: String, fix_hint: &str) -> Diagnostic {
    Diagnostic {
        level: diagnostic::Level::Warning as i32,
        code: CODE.to_string(),
        title: format!("`{job}` takes or hands on no outputs"),
        message,
        fix_hint: fix_hint.to_string(),
        loc: None,
    }
}
