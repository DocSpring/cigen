//! Which skipped producers a running job restores the outputs of (DIRECTION.md, "Restoring a
//! skipped producer's outputs"): the edges along which the plan may skip a need while the job
//! runs. The GitHub provider generates the restore for each of them and passes them to the
//! planner (`--restores`); the local `cigen plan` and `cigen replay` read the same edges from here.
//!
//! A planned producer saves its outputs with its own pass when it has `artifacts:`, isn't a
//! GitHub matrix, may record with no condition on other jobs, and runs where the planner does.
//! A job that needs it takes them (the run's artifact, or the entry the plan matched) when it
//! runs where the planner does and its own `if` doesn't decide for itself. Of those, it restores
//! the ones it takes nothing else from (`JobDefinition.restores`, from
//! `orchestrator::after_checks::restored_needs`).

use super::condition::{configured_condition, decides_itself};
use super::install::{cigen_from, runner_platforms, runs_in_container};
use super::matrix::runs_github_matrix;
use super::producers::{needs_of, producers};
use crate::plugin::protocol::JobDefinition;
use crate::schema::RunnerOs;
use std::collections::BTreeSet;

/// Whether `job` runs where the planner does: on a Linux runner, not in a container. A cache
/// entry's version hashes its paths and compression, so the producer and each job that restores
/// it must agree with the planner's lookup.
pub fn caches_like_planner(job: &JobDefinition) -> bool {
    let container = runs_in_container(job)
        || (!job.image.trim().is_empty() && crate::schema::is_container_image(&job.image));
    let platforms = runner_platforms(job);
    !container
        && !platforms.is_empty()
        && platforms
            .iter()
            .all(|platform| platform.is_some_and(|platform| platform.os == RunnerOs::Linux))
}

/// The jobs of a workflow, as the planner reads them.
pub struct Graph<'a, 'b> {
    pub jobs: &'a [JobDefinition],
    pub install_job: Option<&'a str>,
    pub is_planned: &'b dyn Fn(&str) -> bool,
}

impl<'a> Graph<'a, '_> {
    /// Whether planned job `job` carries its outputs and saves them as its own pass record, in
    /// place of the gate's: it has `artifacts:`, isn't a GitHub matrix, the gate could record it
    /// with no condition on other jobs, and it runs where the planner does.
    pub fn saves_own_record(&self, job: &JobDefinition) -> bool {
        // A job whose own `if` decides for itself records only once every job it waits for
        // passed: a condition on other jobs.
        let waits = !needs_of(job, self.jobs).is_empty()
            || cigen_from(job, self.jobs, self.install_job).is_some();
        let own_decides = configured_condition(job)
            .ok()
            .flatten()
            .is_some_and(|own| decides_itself(&own));
        (self.is_planned)(&job.id)
            && !job.artifacts.is_empty()
            && !runs_github_matrix(job)
            && producers(job, self.jobs, self.is_planned).is_some_and(|ids| ids.is_empty())
            && !(own_decides && waits)
            && caches_like_planner(job)
    }

    /// The producers among `job`'s needs whose outputs it takes: when it runs where the planner
    /// does and its own `if` doesn't decide for itself.
    pub fn receives(&self, job: &JobDefinition) -> Vec<&'a JobDefinition> {
        let own_decides = configured_condition(job)
            .ok()
            .flatten()
            .is_some_and(|own| decides_itself(&own));
        if own_decides || job.extra.contains_key("uses") || !caches_like_planner(job) {
            return Vec::new();
        }
        let mut seen = BTreeSet::new();
        job.needs
            .iter()
            .filter_map(|need| self.jobs.iter().find(|candidate| candidate.id == *need))
            .filter(|producer| seen.insert(producer.id.as_str()))
            .filter(|producer| self.saves_own_record(producer))
            .collect()
    }

    /// The producers `job` restores where the plan skips them: those it takes the outputs of
    /// and takes nothing else from (its `restores`).
    pub fn restored(&self, job: &JobDefinition) -> Vec<&'a JobDefinition> {
        self.receives(job)
            .into_iter()
            .filter(|producer| job.restores.contains(&producer.id))
            .collect()
    }
}

/// `(job, a producer whose outputs it restores)`, over every job in `jobs`: edges that don't make
/// the producer run when the job runs.
pub fn edges(
    jobs: &[JobDefinition],
    install_job: Option<&str>,
    is_planned: &dyn Fn(&str) -> bool,
) -> BTreeSet<(String, String)> {
    let graph = Graph {
        jobs,
        install_job,
        is_planned,
    };
    jobs.iter()
        .flat_map(|job| {
            graph
                .restored(job)
                .into_iter()
                .map(|producer| (job.id.clone(), producer.id.clone()))
        })
        .collect()
}
