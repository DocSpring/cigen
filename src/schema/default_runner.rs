//! A workflow's `runs_on`: the runner of each of its jobs that names none of its own.
//!
//! A job names its runner with a runner label or an expression in `image:` (`macos-15`,
//! `${{ matrix.os }}`), or a `runs-on` in its `github:` block. Every other job, one with no
//! `image:` or a container image there, runs on its workflow's `runs_on`, or `ubuntu-latest`
//! without one; a container image stays the job's container. The default goes into the hash of
//! each job that takes it, and only those: a job that names its own runner doesn't rerun when
//! the default changes.

use super::{CigenConfig, Job, RunnerLabels, is_container_image};
use serde_yaml::Value;

impl Job {
    /// Whether the job names its own runner: a `runs-on` in its `github:` block, or a runner label
    /// or an expression it wrote as its `image:` (not the `ubuntu-latest` a job without one gets).
    pub fn names_its_runner(&self) -> bool {
        let runs_on = self
            .github
            .as_ref()
            .is_some_and(|github| github.contains_key(Value::from("runs-on")));
        let image = self.image.trim();
        let label = !image.is_empty() && !is_container_image(image);
        runs_on || (label && (self.image_written || self.image != super::job::default_image()))
    }
}

impl CigenConfig {
    /// The runner `job` takes from its workflow's `runs_on`, if it names none of its own and its
    /// workflow has one.
    pub fn default_runs_on(&self, job: &Job) -> Option<&RunnerLabels> {
        if job.names_its_runner() {
            return None;
        }
        let workflow = job.workflow.as_deref().unwrap_or("ci");
        self.workflows.get(workflow)?.runs_on.as_ref()
    }
}

#[cfg(test)]
#[path = "default_runner_tests.rs"]
mod tests;
