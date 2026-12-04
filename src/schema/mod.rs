//! Config types: jobs, workflows, commands and steps as written in a config, and the
//! flattened `CigenConfig` the generator works from.
mod command;
mod config;
mod document;
mod env;
mod github_runner;
mod install;
mod job;
pub mod json;
mod module_use;
mod pass_store;
mod runner_os;
mod step;
mod step_parse;
mod workflow;

pub use command::{CommandDefinition, CommandParameter};
pub use config::CigenConfig;
pub use document::{ConfigDocument, WorkflowDocument};
pub use github_runner::is_container_image;
pub use install::CigenInstall;
pub use job::{Job, JobMatrix, MatrixScalar};
pub use module_use::ModuleUse;
pub use pass_store::PassStoreConfig;
pub use runner_os::{
    Arch, Platform, RunnerOs, build_platform, can_run_build, labels as runner_labels,
    matrix_entries, runner_oses, runner_platforms,
};
pub use step::{
    Artifact, RestoreCacheDefinition, RunCommand, RunStep, RunStepOptions, SaveCacheDefinition,
    Step, UsesStep,
};
pub use workflow::{
    SkipMode, StageDefinition, WorkflowCondition, WorkflowConditionKind, WorkflowConfig,
};
