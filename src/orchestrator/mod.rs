/// Job dependency graph and orchestration
mod convert;
mod dag;
mod job_names;
pub mod matrix;
mod workflow;

pub use dag::{ConcreteJob, JobDAG, job_instances};
pub use workflow::{FileFragment, GenerationResult, MergeStrategy, WorkflowOrchestrator};
