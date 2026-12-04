//! Config types: jobs, workflows, commands and steps as written in a config, and the
//! flattened `CigenConfig` the generator works from.
mod command;
mod config;
mod document;
mod env;
mod install;
mod job;
pub mod json;
mod module_use;
mod step;
mod step_parse;
mod workflow;

pub use command::{CommandDefinition, CommandParameter};
pub use config::CigenConfig;
pub use document::{ConfigDocument, WorkflowDocument};
pub use install::CigenInstall;
pub use job::{Job, JobMatrix, MatrixScalar};
pub use module_use::ModuleUse;
pub use step::{
    Artifact, RestoreCacheDefinition, RunCommand, RunStep, RunStepOptions, SaveCacheDefinition,
    Step, UsesStep,
};
pub use workflow::{
    SkipMode, StageDefinition, WorkflowCondition, WorkflowConditionKind, WorkflowConfig,
};
