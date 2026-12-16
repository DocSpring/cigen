//! Warnings for `artifacts:` that hand nothing on. A producer hands its outputs on only when it
//! saves its own pass record (`saves_own_record`), and a job that needs it takes them only when
//! it can unpack them (`unpacks_on`) and its `if` doesn't decide for itself (`receives`). Outside
//! those, the job's steps run without the files, so `cigen generate` says which and why.

use super::Planning;
use cigen::plugin::protocol::{Diagnostic, JobDefinition, diagnostic};

pub(crate) const CODE: &str = "GITHUB_ARTIFACTS_HANDED_TO_NO_JOB";

impl Planning<'_> {
    /// One warning per job with `artifacts:` that saves no record of its own, and per job that
    /// needs one that does but can't take its outputs.
    pub(crate) fn artifact_warnings(&self, workflow: &str) -> Vec<Diagnostic> {
        let mut warnings = Vec::new();
        for job in self.jobs {
            if !job.artifacts.is_empty() && !self.saves_own_record(&job.id) {
                let reason = self.why_no_record(job);
                warnings.push(warning(
                    workflow,
                    &job.id,
                    format!(
                        "job `{}` lists `artifacts:`, but {reason}, so cigen hands its outputs to no job: a job that needs it runs without them",
                        job.id
                    ),
                    "run the job under the planner on a Linux runner, not in a container, or drop `artifacts:`",
                ));
            }
            let taken: Vec<&str> = self.receives(job).iter().map(|p| p.id.as_str()).collect();
            // A Windows or macOS job reads a skipped producer's entry only from a GitHub-hosted
            // Linux runner: from any other, it takes the run artifact and the producer runs.
            for producer in self.receives(job) {
                let need = &producer.id;
                if job.restores.contains(need)
                    && !cigen::planning::restored::unpacks_from(job, producer)
                {
                    warnings.push(warning(
                        workflow,
                        &job.id,
                        format!(
                            "job `{}` runs on Windows or macOS, where a skipped producer's cache entry lands where the job reads it only from a GitHub-hosted Linux runner (`ubuntu-latest`, `ubuntu-24.04`), and `{need}` doesn't run on one, so `{need}` runs whenever `{}` does to hand its outputs on",
                            job.id, job.id
                        ),
                        &format!("run `{need}` on a GitHub-hosted Linux runner, or run `{}` on Linux", job.id),
                    ));
                }
            }
            for need in job.needs.iter().filter(|need| self.saves_own_record(need)) {
                if taken.contains(&need.as_str()) {
                    continue;
                }
                let (reason, fix) = self.why_not_taken(job);
                warnings.push(warning(
                    workflow,
                    &job.id,
                    format!(
                        "job `{}` needs `{need}`, which lists `artifacts:`, but {reason}, so it runs without `{need}`'s outputs, and `{need}` runs whenever it does",
                        job.id
                    ),
                    &fix,
                ));
            }
        }
        warnings
    }

    /// Why `job` takes no outputs from `need`, a producer that saves its own record, and the fix.
    fn why_not_taken(&self, job: &JobDefinition) -> (String, String) {
        let general = "run the job outside a container, on a Linux runner or a GitHub-hosted Windows or macOS one, with an `if` that doesn't decide for itself".to_string();
        if job.extra.contains_key("uses") {
            return ("it calls a reusable workflow".into(), general);
        }
        if cigen::planning::restored::unpacks_on(job).is_none() {
            return (
                "it doesn't run outside a container on a Linux runner or a GitHub-hosted Windows or macOS one".into(),
                general,
            );
        }
        ("its `if` decides for itself".into(), general)
    }

    /// Why job `job`, which lists `artifacts:`, saves no pass record of its own.
    fn why_no_record(&self, job: &JobDefinition) -> String {
        let name = job.id.as_str();
        if !self.is_planned(name) {
            return match self.always.get(name) {
                Some(reason) => format!("the planner leaves it out ({reason})"),
                None => "the planner leaves it out (its `if` decides for itself)".to_string(),
            };
        }
        if !super::restore::caches_like_planner(job) {
            return "it doesn't run on a Linux runner outside a container".to_string();
        }
        "the gate records its pass only after other jobs".to_string()
    }
}

fn warning(workflow: &str, job: &str, message: String, fix_hint: &str) -> Diagnostic {
    Diagnostic {
        level: diagnostic::Level::Warning as i32,
        code: CODE.to_string(),
        title: format!("`{job}` takes or hands on no outputs in workflow '{workflow}'"),
        message,
        fix_hint: fix_hint.to_string(),
        loc: None,
    }
}

#[cfg(test)]
#[path = "artifact_warnings_tests.rs"]
mod tests;
