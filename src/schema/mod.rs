//! Config types: jobs, workflows, commands and steps as written in a config, and the
//! flattened `CigenConfig` the generator works from.
mod command;
mod config;
mod document;
mod env;
mod github_job;
mod github_matrix;
mod github_runner;
mod install;
mod job;
pub mod json;
mod module_use;
mod pass_store;
pub mod placement;
mod planner;
mod platform;
mod runner_os;
mod step;
mod step_parse;
mod vendor_labels;
mod workflow;

pub use command::{CommandDefinition, CommandParameter};
pub use config::CigenConfig;
pub use document::{ConfigDocument, WorkflowDocument};
pub use github_job::is_reusable_caller;
pub use github_matrix::matrix_entries;
pub use github_runner::is_container_image;
pub use install::CigenInstall;
pub use job::{Job, JobMatrix, MatrixScalar};
pub use module_use::ModuleUse;
pub use pass_store::{PassStoreConfig, S3PassStoreConfig, WRITE_ENVIRONMENT};
pub use planner::{DEFAULT_PLANNER_RUNNER, PlannerConfig, RunnerLabels};
pub use platform::{Arch, Platform, build_platform, can_run_build};
pub use runner_os::{RunnerOs, labels as runner_labels, runner_oses, runner_platforms};
pub use step::{
    Artifact, RestoreCacheDefinition, RunCommand, RunStep, RunStepOptions, SaveCacheDefinition,
    Step, UsesStep,
};
pub use workflow::{
    SkipMode, StageDefinition, WorkflowCondition, WorkflowConditionKind, WorkflowConfig,
};
