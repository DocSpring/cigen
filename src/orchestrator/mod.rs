/// Job dependency graph and orchestration
pub mod after_checks;
pub mod command_env;
mod convert;
pub(crate) mod dag;
mod diagnostics;
pub(crate) mod job_names;
pub mod matrix;
mod matrix_commands;
pub(crate) use matrix_commands::inline as inline_matrix_commands;
mod matrix_expr;
mod matrix_fold;
pub mod matrix_settings;
mod needs;
mod workflow;

pub use convert::{config_to_proto, need_why, step_to_proto, unplaced_why};
pub use dag::{ConcreteJob, JobDAG, job_instances};
pub use needs::{generated_needs, hashed_needs};
pub use workflow::{
    FileFragment, GenerationResult, MergeStrategy, WorkflowOrchestrator, expand_instances,
};
