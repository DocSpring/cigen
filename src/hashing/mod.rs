//! Hashing what a job depends on: file digests (`files`) and a job's hash with the inputs
//! that went into it (`job`, computed in `hasher`).

pub mod command;
pub mod definition;
mod derived_config;
pub mod every_file;
pub mod excludes;
mod files;
pub mod floating;
mod hasher;
mod job;
mod links;
mod matrix;
mod needs;
pub mod never_skips;
mod patterns;
mod pipeline;
mod pipeline_contexts;
mod runs_on;

pub use files::{FileHasher, HOSTED_WINDOWS_CHECKOUT, HashCache, reads_untracked_elsewhere};
pub use hasher::HASH_FORMAT;
pub use job::{
    DeclaredInput, DerivedFile, DerivedInputs, DerivedPattern, JobHash, NeededJob, PatternFiles,
    Submodule, hash_job,
};
pub(crate) use links::resolve_path;
pub use pipeline::PipelineValues;
