//! A job's in-job skip flow: its hash, its pass lookup and the steps that record its pass.

use crate::context::Context;
use crate::planner::Planning;
use crate::runs_on::RunsOn;
use crate::scripts::StepScripts;
use crate::skip::{FlowFlags, Matrix, SkipFlow, build_skip_flow};
use cigen::planning::condition::{configured_condition, decides_itself};
use cigen::plugin::protocol::JobDefinition;

/// What a job's skip flow is built from.
pub(super) struct Flow<'a> {
    pub job: &'a JobDefinition,
    pub jobs: &'a [JobDefinition],
    pub context: &'a Context<'a>,
    pub planning: Option<&'a Planning<'a>>,
    pub scripts: StepScripts,
    pub matrix: &'a Matrix,
    pub runs_on: &'a RunsOn,
    /// The job runs GitHub's own matrix, planned as one unit.
    pub planned_matrix: bool,
}

impl Flow<'_> {
    pub(super) fn build(&self) -> anyhow::Result<SkipFlow> {
        let job = self.job;
        let mut flow = build_skip_flow(
            &job.id,
            self.scripts,
            &job.config_id,
            &self.context.config_flag,
            &job.modules_digest,
            self.matrix,
            self.runs_on,
            FlowFlags {
                // An entry hashes with the plan's action commits: it checks them before recording.
                checked: self.planned_matrix
                    && self
                        .planning
                        .is_some_and(|planning| planning.resolves_action_refs(job)),
                // Its command inputs with `name:` reach its steps through `$GITHUB_ENV`.
                export_env: job.command_env,
            },
        );
        if configured_condition(job)?.is_some_and(|own| decides_itself(&own)) {
            let behind_one = crate::artifacts::needs_of(job, self.jobs)
                .into_iter()
                .any(|need| {
                    configured_condition(need)
                        .ok()
                        .flatten()
                        .is_some_and(|own| decides_itself(&own))
                });
            if behind_one {
                flow.never_record();
            } else {
                flow.record_only_when_needs_succeeded();
            }
        }
        if self.planned_matrix
            && let Some(planning) = self.planning
            && let Some(condition) = no_downloader_runs(job, self.jobs, planning)
        {
            flow.look_up_only_when(&condition);
        }
        crate::producers::guard_record(&mut flow, job, self.jobs, self.planning);
        Ok(flow)
    }
}

/// For an entry of a planned GitHub matrix, the condition under which no job that downloads
/// artifacts from it (directly or through other jobs) runs, so the entry may skip its steps on
/// its own pass: each planned downloader's plan is `skip` (a planned job runs on any other value,
/// an empty one included). An unplanned downloader may run on
/// any commit, so its producer never looks up (`false`). `None` when nothing downloads from it.
/// The plan runs a planned matrix because a downloader needs it; an entry that skipped its steps
/// would upload nothing, and the downloader would fail (#608).
fn no_downloader_runs(
    job: &JobDefinition,
    jobs: &[JobDefinition],
    planning: &Planning<'_>,
) -> Option<String> {
    let downloaders: Vec<&JobDefinition> = (jobs.iter())
        .filter(|other| cigen::planning::downloads_artifacts(other))
        .filter(|other| {
            (crate::artifacts::needs_of(other, jobs).iter()).any(|need| need.id == job.id)
        })
        .collect();
    if downloaders.is_empty() {
        return None;
    }
    if downloaders
        .iter()
        .any(|other| !planning.is_planned(&other.id))
    {
        return Some("false".to_string());
    }
    let clauses: Vec<String> = (downloaders.iter())
        .map(|other| {
            format!(
                "needs.{}.outputs.plan_{} == 'skip'",
                crate::planner::PLAN_JOB,
                other.id
            )
        })
        .collect();
    Some(clauses.join(" && "))
}
