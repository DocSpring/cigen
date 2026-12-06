//! What the planner asks of the job graph: which jobs a job waits for, and whether hashing it
//! meets a planned job, a module or an action ref.

use super::{PASSED, PLAN_JOB, Planning, condition};
use crate::job::cigen_from;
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
    pub(crate) fn needs_passed(&self, name: &str) -> Option<String> {
        let job = self.planned.get(name)?;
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

    /// The jobs behind each of `job`'s direct needs whose own `if` decides for itself (`always()`,
    /// `!cancelled()`), other than its direct needs. Such a need can succeed after one of them
    /// failed, and GitHub's `needs` context shows a job only its own needs, so `job` waits for
    /// them itself to keep GitHub's rule that a failure anywhere behind a job skips it (#272).
    pub(super) fn behind_deciding_needs(&self, job: &'a JobDefinition) -> Vec<&'a str> {
        let direct = self.needs(job);
        let mut found = BTreeSet::new();
        for need in &direct {
            for candidate in self
                .jobs
                .iter()
                .filter(|candidate| candidate.id == *need || candidate.config_id == *need)
            {
                let decides = condition::configured_condition(candidate)
                    .ok()
                    .flatten()
                    .is_some_and(|own| condition::decides_itself(&own));
                if decides {
                    found.extend(self.all_needs(candidate));
                }
            }
        }
        let named_directly = |id: &str| {
            self.jobs.iter().any(|candidate| {
                candidate.id == id
                    && (direct.contains(&candidate.id.as_str())
                        || direct.contains(&candidate.config_id.as_str()))
            })
        };
        found.into_iter().filter(|id| !named_directly(id)).collect()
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
