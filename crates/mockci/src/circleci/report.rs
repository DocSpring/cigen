//! What a simulated CircleCI pipeline did.

use crate::report::{JobReport, Outcome, RunReport};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone)]
pub struct PipelineReport {
    /// The setup workflow, when `.circleci/config.yml` has `setup: true`.
    pub setup: Option<RunReport>,
    /// The workflows that ran: the continued config's after a setup workflow, otherwise the
    /// config's own. A workflow whose `when` is false isn't here.
    pub workflows: BTreeMap<String, RunReport>,
    /// The pipeline parameters those workflows saw.
    pub parameters: BTreeMap<String, String>,
    /// True when the setup workflow called `continuation/finish` instead of continuing.
    pub finished: bool,
}

impl PipelineReport {
    fn all_jobs(&self) -> impl Iterator<Item = &JobReport> {
        self.setup
            .iter()
            .chain(self.workflows.values())
            .flat_map(|run| run.jobs.values())
    }

    /// The job named `name` in any workflow. Panics if none or several have that name.
    pub fn job(&self, name: &str) -> &JobReport {
        let found: Vec<_> = self.all_jobs().filter(|job| job.id == name).collect();
        match found.as_slice() {
            [job] => job,
            [] => panic!("the pipeline has no job `{name}`\n{self}"),
            _ => panic!("several workflows have a job `{name}`\n{self}"),
        }
    }

    /// True when a job named `name` ran (it exists and wasn't blocked).
    pub fn ran(&self, name: &str) -> bool {
        self.all_jobs()
            .any(|job| job.id == name && job.result != Outcome::Skipped)
    }

    /// Failure if any job failed, otherwise success.
    pub fn conclusion(&self) -> Outcome {
        if self.all_jobs().any(|job| job.result == Outcome::Failure) {
            Outcome::Failure
        } else {
            Outcome::Success
        }
    }
}

impl fmt::Display for PipelineReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(setup) = &self.setup {
            write!(f, "setup workflow: {setup}")?;
        }
        if self.finished {
            writeln!(f, "setup finished the pipeline without continuing")?;
        }
        if !self.parameters.is_empty() {
            writeln!(f, "parameters: {:?}", self.parameters)?;
        }
        for (name, run) in &self.workflows {
            write!(f, "workflow {name}: {run}")?;
        }
        Ok(())
    }
}
