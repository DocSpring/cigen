//! `--pipeline-value` and `--uses-pipeline-value`, shared by `cigen hash`, `cigen plan` and
//! `cigen explain`, so the setup job's plan and each job's own hash step hash the same values.

use anyhow::Result;
use cigen::hashing::PipelineValues;
use clap::Args;

#[derive(Debug, Args, Default)]
pub struct PipelineValueArgs {
    /// A pipeline value, as CircleCI filled it in (`pipeline.parameters.suite=quick`). The
    /// first `=` ends the name; the value is the rest, whatever it holds
    #[arg(long = "pipeline-value", value_name = "NAME=VALUE")]
    pub values: Vec<String>,

    /// A job that uses a pipeline value, by config id (`build=pipeline.parameters.suite`). The
    /// value goes into that job's hash, and so into the hash of every job that needs it
    #[arg(long = "uses-pipeline-value", value_name = "JOB=NAME")]
    pub uses: Vec<String>,

    /// GitHub: what a job's `runs-on` resolved to in this run, by config id, for a job that
    /// states `runner_platform` (`test="ubuntu-latest"`). It goes into that job's hash, and so
    /// into the hash of every job that needs it
    #[arg(long = "runs-on", value_name = "JOB=VALUE")]
    pub runs_on: Vec<String>,
}

impl PipelineValueArgs {
    pub fn parse(&self) -> Result<PipelineValues> {
        PipelineValues::parse(&self.values, &self.uses)?.with_runs_on(&self.runs_on)
    }
}
