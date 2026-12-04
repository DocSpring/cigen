//! Hashing what a job depends on: file digests (`files`) and a job's hash with the inputs
//! that went into it (`job`).

mod files;
mod job;

pub use files::{FileHasher, HashCache};
pub use job::{DeclaredInput, DerivedFile, DerivedInputs, JobHash, PatternFiles, hash_job};
