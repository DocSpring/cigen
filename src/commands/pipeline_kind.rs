//! `--branch`, `--tag`, `--schedule` and `--manual`: what started a CircleCI pipeline, as the
//! setup job passes it to `cigen flags` (for jobs with `triggers:`) and to
//! `cigen plan --write-contexts` (for contexts with `when:`), so both read it alike.

use cigen::commit_flags::pipeline::Pipeline;
use clap::Args;

#[derive(Debug, Args, Default)]
pub struct PipelineKindArgs {
    /// The branch the pipeline builds, for jobs with `triggers:`. Without it (or `--tag`), the
    /// pipeline isn't known, and every such job is left out
    #[arg(long = "branch", value_name = "BRANCH")]
    pub branch: Option<String>,

    /// The tag the pipeline builds (empty for none)
    #[arg(long = "tag", value_name = "TAG")]
    pub tag: Option<String>,

    /// The pipeline is scheduled: the schedule's name, or empty when the project's integration
    /// doesn't give it
    #[arg(long = "schedule", value_name = "NAME")]
    pub schedule: Option<String>,

    /// A workflow this pipeline was started by hand for (`run_<workflow>` set; repeatable)
    #[arg(long = "manual", value_name = "WORKFLOW")]
    pub manual: Vec<String>,
}

impl PipelineKindArgs {
    /// The pipeline, or `None` when neither `--branch` nor `--tag` describes it.
    pub fn pipeline(&self) -> Option<Pipeline> {
        (self.branch.is_some() || self.tag.is_some()).then(|| Pipeline {
            branch: self.branch.clone().unwrap_or_default(),
            tag: self.tag.clone().unwrap_or_default(),
            schedule: self.schedule.clone(),
            manual: self.manual.iter().cloned().collect(),
        })
    }
}
