//! Why the loader left a mixed-OS GitHub matrix whole (`crate::config::split_matrix`).

/// Why the loader left a mixed-OS GitHub matrix whole, and what would let it split, when that
/// isn't writing the job as a cigen `matrix:`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unsplit {
    pub reason: String,
    pub fix: Option<String>,
}
