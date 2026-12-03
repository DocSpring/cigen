//! Config types: jobs, workflows, commands and steps as written in a config, and the
//! flattened `CigenConfig` the generator works from.
mod command;
mod config;
mod job;
mod step;
mod workflow;

pub use command::{CommandDefinition, CommandParameter};
pub use config::CigenConfig;
pub use job::{Job, JobMatrix, PackageSpec};
pub use step::{
    Artifact, RestoreCacheDefinition, RunStepOptions, SaveCacheDefinition, Step, UsesStep,
};
pub use workflow::{StageDefinition, WorkflowCondition, WorkflowConditionKind, WorkflowConfig};
