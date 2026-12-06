//! What the planner asks of the job graph: which jobs a job waits for, and whether hashing it
//! meets a planned job, a module or an action ref.

use super::Planning;
use crate::job::cigen_from;
use cigen::plugin::protocol::JobDefinition;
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
