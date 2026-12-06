//! What the planner asks of the job graph: which jobs a job waits for, and whether hashing it
//! meets a planned job, a module or an action ref.

use super::{PASSED, PLAN_JOB, Planning, condition};
use crate::job::cigen_from;
use cigen::planning::downloads_artifacts;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

impl<'a> Planning<'a> {
    /// Whether `job` waits, directly or through other jobs, for a planned job.
    pub(super) fn follows_a_planned_job(&self, job: &JobDefinition) -> bool {
        let by_id: BTreeMap<&str, &JobDefinition> =
            self.jobs.iter().map(|job| (job.id.as_str(), job)).collect();
        let mut seen = BTreeSet::new();
        let mut queue = self.needs(job);
        while let Some(need) = queue.pop() {
            if self.is_planned(need) {
                return true;
            }
            if seen.insert(need)
                && let Some(need) = by_id.get(need)
            {
                queue.extend(self.needs(need));
            }
        }
        false
    }

    /// Whether hashing `job` meets a module: its own, or one of a job it needs (whose hash
    /// it covers), so it may resolve a Rust channel its plan can hand it.
    pub(crate) fn hashes_modules(&self, job: &JobDefinition) -> bool {
        self.hashing_meets(job, |job| !job.modules_digest.is_empty())
    }

    /// Whether hashing `job` resolves an action's tag or branch: its own, or one of a job it
    /// needs, whose commit its plan can hand it.
    pub(crate) fn resolves_action_refs(&self, job: &JobDefinition) -> bool {
        self.hashing_meets(job, |job| job.action_refs)
    }

    /// Whether `job`, or a job it needs, directly or through others, is one `meets`.
    fn hashing_meets(&self, job: &JobDefinition, meets: impl Fn(&JobDefinition) -> bool) -> bool {
        let by_id: BTreeMap<&str, &JobDefinition> =
            self.jobs.iter().map(|job| (job.id.as_str(), job)).collect();
        let mut seen = BTreeSet::new();
        let mut queue = vec![job];
        while let Some(job) = queue.pop() {
            if meets(job) {
                return true;
            }
            for need in &job.needs {
                if seen.insert(need.as_str())
                    && let Some(need) = by_id.get(need.as_str())
                {
                    queue.push(need);
                }
            }
        }
        false
    }

    /// Every job `job` waits for, directly or through other jobs, by generated id: a need
    /// names a job's id, or the config id its matrix instances share.
    pub(super) fn all_needs(&self, job: &'a JobDefinition) -> BTreeSet<&'a str> {
        let mut found = BTreeSet::new();
        let mut queue = self.needs(job);
        while let Some(need) = queue.pop() {
            for candidate in self
                .jobs
                .iter()
                .filter(|candidate| candidate.id == need || candidate.config_id == need)
            {
                if found.insert(candidate.id.as_str()) {
                    queue.extend(self.needs(candidate));
                }
            }
        }
        found
    }

    /// What else job `name` needs before the gate records its pass. A planned job whose own `if`
    /// decides for itself (a downloader with `!cancelled()` or `always()`) can succeed while a job
    /// it needs failed or was cancelled: it then passed on a broken job's output, and records
    /// nothing. Every job it waits for, directly or not, must have passed: a need that was
    /// skipped, by its own `if` or after a failure upstream, produced no artifacts. A plan skip
    /// can't stand in for a pass: the plan runs every job a running job needs. The exception is a
    /// job that runs only when something failed or was cancelled, which skips on a green run.
    ///
    /// A downloader that waits for a job the plan leaves out and that checks its own pass in the
    /// job (`skip: in_job`, a GitHub matrix...) never records: that job may have skipped its
    /// steps and uploaded nothing, and a `continue-on-error` download then lets it pass on
    /// nothing (#273). `cigen generate` warns about it (`GITHUB_ARTIFACT_FROM_SKIPPING_JOB`).
    pub(crate) fn needs_passed(&self, name: &str) -> Option<String> {
        let job = self.planned.get(name)?;
        if downloads_artifacts(job) && self.waits_for_an_in_job_skip(job) {
            return Some("false".to_string());
        }
        let own = condition::configured_condition(job).ok().flatten()?;
        if !condition::decides_itself(&own) {
            return None;
        }
        let clauses: Vec<String> = self
            .all_needs(job)
            .into_iter()
            .map(|need| {
                if self.is_planned(need) {
                    format!("needs.{need}.outputs.{PASSED} == 'true'")
                } else if self.runs_only_on_failure_or_cancel(need) {
                    // A `failure()` job skips on every green run, so skipped is fine: what it
                    // waits for is among this job's needs, which must pass.
                    format!(
                        "(needs.{need}.result == 'success' || needs.{need}.result == 'skipped')"
                    )
                } else {
                    format!("needs.{need}.result == 'success'")
                }
            })
            .collect();
        (!clauses.is_empty()).then(|| clauses.join(" && "))
    }

    /// Whether `job` waits, directly or not, for a job the plan leaves out that skips its own
    /// steps in the job when it finds its pass. A job that runs only when something failed or
    /// was cancelled doesn't count: it skips on every green run, the only kind that records.
    fn waits_for_an_in_job_skip(&self, job: &'a JobDefinition) -> bool {
        self.all_needs(job).into_iter().any(|need| {
            !self.is_planned(need)
                && !self.runs_only_on_failure_or_cancel(need)
                && self
                    .jobs
                    .iter()
                    .any(|candidate| candidate.id == need && candidate.skip_flow)
        })
    }

    fn runs_only_on_failure_or_cancel(&self, id: &str) -> bool {
        self.jobs
            .iter()
            .filter(|job| job.id == id)
            .filter_map(|job| condition::configured_condition(job).ok().flatten())
            .any(|own| cigen::planning::condition::runs_only_on_failure_or_cancel(&own))
    }

    pub(crate) fn is_planned(&self, id: &str) -> bool {
        self.planned.contains_key(id)
    }

    /// Every job a job waits for: its own `needs`, then the install job if it takes cigen from
    /// it (`cigen_from`).
    pub(super) fn needs(&self, job: &'a JobDefinition) -> Vec<&'a str> {
        let mut needs: Vec<&str> = job.needs.iter().map(String::as_str).collect();
        if let Some(install) = cigen_from(job, self.jobs, self.install_job)
            && !needs.contains(&install)
        {
            needs.push(install);
        }
        needs
    }
}

/// Adds the planner to a rendered job's `needs`, once, after the job's own.
pub(super) fn need_planner(job_map: &mut Mapping) {
    add_need(job_map, PLAN_JOB);
}

/// Adds `need` to a rendered job's `needs`, once, after the job's own.
pub(super) fn add_need(job_map: &mut Mapping, need: &str) {
    match job_map.get_mut("needs") {
        Some(Value::Sequence(needs)) => {
            if !needs.iter().any(|name| name.as_str() == Some(need)) {
                needs.push(need.into());
            }
        }
        _ => {
            job_map.insert("needs".into(), Value::Sequence(vec![need.into()]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cigen::plugin::protocol::{Step, UsesStep, step::StepType};

    fn job(id: &str, needs: &[&str], skip_mode: &str, skip_flow: bool) -> JobDefinition {
        JobDefinition {
            id: id.into(),
            config_id: id.into(),
            needs: needs.iter().map(|need| need.to_string()).collect(),
            skip_mode: skip_mode.into(),
            skip_flow,
            ..JobDefinition::default()
        }
    }

    fn downloader() -> JobDefinition {
        let mut report = job("report", &["build"], "planner", true);
        report.steps.push(Step {
            step_type: Some(StepType::Uses(UsesStep {
                module: "actions/download-artifact@v4".into(),
                ..UsesStep::default()
            })),
        });
        report
    }

    fn report_needs_passed(build: JobDefinition) -> Option<String> {
        let jobs = [build, downloader()];
        let planning = Planning::new(&jobs, None, "cigen_gate".into())
            .unwrap()
            .unwrap();
        assert!(planning.is_planned("report") && !planning.is_planned("build"));
        planning.needs_passed("report")
    }

    #[test]
    fn a_downloader_behind_a_left_out_in_job_skip_never_records() {
        let build = job("build", &[], "in_job", true);
        assert_eq!(report_needs_passed(build).as_deref(), Some("false"));
    }

    /// A left-out need without a skip flow (such as the `cigen_install` job) runs every time,
    /// so it always uploads.
    #[test]
    fn a_left_out_need_without_a_skip_flow_doesnt_stop_the_record() {
        let build = job("build", &[], "in_job", false);
        assert_eq!(report_needs_passed(build), None);
    }
}
