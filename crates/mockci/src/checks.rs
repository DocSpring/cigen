//! What branch protection sees for a commit: each check run's state, by name, from the runs
//! of that commit. A required check is satisfied by `Success` or `Skipped` (GitHub counts a job
//! skipped by its `if:` as passing), blocked by `Failure` or `Cancelled`, and waits for good when nothing
//! reported it (`Pending`): a workflow that never started, or a job it doesn't have.

use crate::report::{Outcome, RunReport};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Success,
    Skipped,
    Failure,
    /// The job was cancelled. Like a failure, it blocks a merge.
    Cancelled,
    Pending,
}

impl Check {
    /// Whether a required check in this state lets the pull request merge.
    pub fn passes(self) -> bool {
        matches!(self, Check::Success | Check::Skipped)
    }
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Check::Success => "success",
            Check::Skipped => "skipped",
            Check::Failure => "failure",
            Check::Cancelled => "cancelled",
            Check::Pending => "pending",
        })
    }
}

/// The check runs of one commit, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checks(BTreeMap<String, Check>);

impl Checks {
    /// The checks the runs reported, in order: a later run's check (a re-run, or another
    /// workflow with a job of the same name) replaces an earlier one's, as the latest check run
    /// of a name is the one branch protection reads.
    pub fn from_runs<'a>(runs: impl IntoIterator<Item = &'a RunReport>) -> Self {
        let mut checks = BTreeMap::new();
        for run in runs.into_iter().filter(|run| run.triggered) {
            for job in run.jobs.values() {
                let check = match job.check_conclusion() {
                    Outcome::Success => Check::Success,
                    Outcome::Skipped => Check::Skipped,
                    Outcome::Failure => Check::Failure,
                    Outcome::Cancelled => Check::Cancelled,
                };
                checks.insert(job.name.clone(), check);
            }
        }
        Self(checks)
    }

    /// The state of the check named `name`: `Pending` if no run reported it.
    pub fn get(&self, name: &str) -> Check {
        self.0.get(name).copied().unwrap_or(Check::Pending)
    }

    /// Every check that was reported.
    pub fn all(&self) -> &BTreeMap<String, Check> {
        &self.0
    }

    /// Whether branch protection requiring exactly these checks would let the commit merge.
    pub fn satisfies(&self, required: &[&str]) -> bool {
        required.iter().all(|name| self.get(name).passes())
    }
}

impl fmt::Display for Checks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (name, check) in &self.0 {
            writeln!(f, "check {name}: {check}")?;
        }
        Ok(())
    }
}

impl RunReport {
    /// The check runs this run reported.
    pub fn checks(&self) -> Checks {
        Checks::from_runs([self])
    }
}
