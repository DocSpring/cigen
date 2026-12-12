//! What a simulated run did, for tests to assert on.

use crate::db::CacheEvent;
use crate::event::Event;
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Failure,
    Skipped,
    /// A cancelled run stopped it (`Simulator::cancel_during`).
    Cancelled,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Success => "success",
            Outcome::Failure => "failure",
            Outcome::Skipped => "skipped",
            Outcome::Cancelled => "cancelled",
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct StepReport {
    pub name: String,
    pub id: Option<String>,
    /// The result before `continue-on-error`.
    pub outcome: Outcome,
    /// The result after `continue-on-error`.
    pub conclusion: Outcome,
    pub log: String,
    /// For a step of a local composite action: the name of the job's step that used it.
    pub action: Option<String>,
}

#[derive(Debug, Clone)]
pub struct JobReport {
    pub id: String,
    /// The check run's name: the job's `name:`, or its id.
    pub name: String,
    /// The result dependent jobs see as `needs.<id>.result`. For a job with job-level
    /// `continue-on-error` that failed, this is `success`, while its check run says `failure`
    /// ([`JobReport::check_conclusion`]).
    pub result: Outcome,
    pub steps: Vec<StepReport>,
    pub outputs: BTreeMap<String, String>,
    pub cache_events: Vec<CacheEvent>,
    /// The environment the job ran in, if its `environment` named one (GitHub only).
    pub environment: Option<String>,
    /// The image the job's steps ran in: its first `docker` image (CircleCI only).
    pub image: Option<String>,
    /// Why GitHub failed the job before its first step (an environment's protection rules), or
    /// gave it no entries (a `strategy` that can't be evaluated).
    pub error: Option<String>,
    /// A GitHub matrix job's entries, each a job of its own (`tests (a)`), in the order they
    /// ran. Empty for any other job. The job itself has no steps then: its `result` is what its
    /// dependents see, failure when any entry failed, and its `outputs` are the entries'.
    pub entries: Vec<JobReport>,
}

impl JobReport {
    pub fn step(&self, name: &str) -> &StepReport {
        self.steps
            .iter()
            .find(|step| step.name == name)
            .unwrap_or_else(|| panic!("job `{}` has no step named `{name}`\n{self}", self.id))
    }

    /// The job's check run conclusion. It differs from [`JobReport::result`] only for a job with
    /// job-level `continue-on-error` that failed or timed out. One that failed: GitHub reports
    /// its check run (and the job, in the API) as `failure`, while dependents see `success` and
    /// the run concludes `success`
    /// (https://github.com/DocSpring/cigen/actions/runs/47341914933). One that timed out:
    /// dependents see `success` (checked on GitHub); its check run is taken to say `cancelled`,
    /// as the job's own steps do, which hasn't been checked.
    pub fn check_conclusion(&self) -> Outcome {
        if self.result != Outcome::Success {
            return self.result;
        }
        let stopped = |outcome| self.steps.iter().any(|step| step.conclusion == outcome);
        if stopped(Outcome::Cancelled) {
            Outcome::Cancelled
        } else if stopped(Outcome::Failure) {
            Outcome::Failure
        } else {
            Outcome::Success
        }
    }

    /// True when the named step ran (wasn't skipped by its `if`).
    pub fn ran(&self, name: &str) -> bool {
        self.step(name).outcome != Outcome::Skipped
    }

    /// The matrix entry whose job is named `name` (`tests (a)`).
    pub fn entry(&self, name: &str) -> &JobReport {
        self.entries
            .iter()
            .find(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("job `{}` has no entry `{name}`\n{self}", self.id))
    }
}

impl fmt::Display for JobReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "job {}: {}", self.id, self.result)?;
        if let Some(error) = &self.error {
            writeln!(f, "  error: {error}")?;
        }
        for step in &self.steps {
            writeln!(f, "  [{}] {}", step.conclusion, step.name)?;
            for line in step.log.lines() {
                writeln!(f, "      {line}")?;
            }
        }
        for entry in &self.entries {
            write!(f, "  entry {}: ", entry.name)?;
            write!(f, "{entry}")?;
        }
        for event in &self.cache_events {
            writeln!(
                f,
                "  cache {} {} -> {} ({})",
                event.action,
                event.key,
                event.result,
                event.scope.as_deref().unwrap_or("-")
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct RunReport {
    pub run_id: i64,
    /// `github.run_attempt`: 1, then one more for each re-run.
    pub attempt: u32,
    /// False when the workflow's `on:` doesn't match the event; no jobs ran.
    pub triggered: bool,
    pub conclusion: Outcome,
    pub jobs: BTreeMap<String, JobReport>,
    /// The workflow and event, so the run can be re-run (GitHub Actions runs only).
    pub(crate) origin: Option<RunOrigin>,
}

#[derive(Debug, Clone)]
pub(crate) struct RunOrigin {
    pub workflow: String,
    pub event: Event,
}

impl RunReport {
    pub fn job(&self, id: &str) -> &JobReport {
        self.jobs
            .get(id)
            .unwrap_or_else(|| panic!("run has no job `{id}`\n{self}"))
    }
}

impl fmt::Display for RunReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "run {} (attempt {}): {}",
            self.run_id, self.attempt, self.conclusion
        )?;
        for job in self.jobs.values() {
            write!(f, "{job}")?;
        }
        Ok(())
    }
}
