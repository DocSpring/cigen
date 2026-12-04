/// Job dependency graph and orchestration
mod convert;
mod dag;
mod job_names;
mod workflow;

pub use dag::{ConcreteJob, JobDAG};
pub use workflow::{FileFragment, GenerationResult, MergeStrategy, WorkflowOrchestrator};
