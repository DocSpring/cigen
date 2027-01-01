//! Config types: jobs, workflows, commands and steps as written in a config, and the
//! flattened `CigenConfig` the generator works from.
mod act;
mod command;
mod config;
mod default_runner;
mod document;
mod env;
mod flags;
mod github_job;
mod github_matrix;
mod github_runner;
mod hosted_windows;
pub(crate) mod image_output;
mod inputs;
mod install;
mod job;
mod job_placements;
mod job_skip;
pub mod json;
mod label_map;
mod local_clone;
mod module_use;
mod needs;
mod pass_store;
mod passed_on;
pub mod placement;
mod planner;
mod platform;
mod runner_os;
mod runner_speedups;
mod runs_on_value;
mod step;
mod step_parse;
mod template;
mod triggers;
mod unsplit;
mod vendor_labels;
mod when_skipped;
mod workflow;

pub use act::ActConfig;
pub use command::{CommandDefinition, CommandParameter};
pub use config::CigenConfig;
pub use document::{ConfigDocument, WorkflowDocument};
pub use flags::{FlagConfig, FlagEffect};
pub use github_job::is_reusable_caller;
pub use github_matrix::{matrix_entries, named_entries};
pub use github_runner::is_container_image;
pub use hosted_windows::{hosted, hosted_linux, hosted_macos, hosted_windows};
pub use image_output::ImageOutput;
pub use inputs::{CommandInput, Excluding, GroupGlob, InputList};
pub use install::CigenInstall;
pub use job::{
    EntrySettings, Job, JobMatrix, MatrixScalar, NO_TOOLCHAINS, PipelineContext, describe_row,
};
pub use job_placements::{PlacedForm, PlacementsConfig};
pub use label_map::{mapped_platform, mapping_error};
pub use local_clone::{
    DEFAULT_TIMEOUT as LOCAL_CLONE_TIMEOUT, LocalClone, LocalCloneSetting, ResolvedLocalClone,
};
pub use module_use::ModuleUse;
pub use pass_store::{PassStoreConfig, S3PassStoreConfig, WRITE_ENVIRONMENT};
pub use planner::{DEFAULT_PLANNER_RUNNER, PlannerCheckout, PlannerConfig, RunnerLabels};
pub use platform::{
    Arch, Platform, STATED_PLATFORMS, build_platform, can_run_build, parse_stated, with_stated,
};
pub use runner_os::{
    RunnerOs, labels as runner_labels, runner_arch_fixed, runner_oses, runner_platforms,
};
pub use runner_speedups::{ResolvedSpeedups, RunnerSpeedups, RunnerSpeedupsSetting, is_tmpfs_size};
pub use runs_on_value::{runner_reads_vars, runs_on_value, runs_on_value_in_job};
pub use step::{
    Artifact, RestoreCacheDefinition, RunCommand, RunStep, RunStepOptions, SaveCacheDefinition,
    Step, UsesStep,
};
pub use template::{JobTemplate, Replaced, TemplateOrigin, added_by};
pub use triggers::{JobTriggers, PullRequests, Schedule, Triggers};
pub use unsplit::Unsplit;
pub use when_skipped::WhenSkipped;
pub use workflow::{
    SkipMode, StageDefinition, WorkflowCondition, WorkflowConditionKind, WorkflowConfig,
};
