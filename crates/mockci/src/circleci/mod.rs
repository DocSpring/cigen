//! A CircleCI mode: runs a CircleCI 2.1 config (setup workflows and dynamic config included)
//! with the same simulator, repository, clock and record as the GitHub Actions mode. See
//! `internal_docs/MOCK_CI.md`.

mod cache;
mod cli;
mod config;
mod containers;
mod continuation;
mod env;
mod job;
mod logic;
mod order;
mod params;
mod paths;
mod pipeline;
mod report;
mod steps;
mod tag_filter;
mod template;
mod trigger;
mod workflow_config;
mod workspace;

pub use report::PipelineReport;
pub use trigger::{CircleciIntegration, SCHEDULE_NAME};
