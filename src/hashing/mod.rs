//! Hashing what a job depends on: file digests (`files`) and a job's hash with the inputs
//! that went into it (`job`, computed in `hasher`).

mod files;
mod hasher;
mod job;
mod matrix;
mod needs;

pub use files::{FileHasher, HashCache};
pub use job::{
    DeclaredInput, DerivedFile, DerivedInputs, DerivedPattern, JobHash, NeededJob, PatternFiles,
    hash_job,
};
