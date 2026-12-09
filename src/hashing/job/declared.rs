//! A job's declared `inputs` as `cigen explain` shows them: each entry, its patterns and the
//! files, submodules and excludes of each.

use serde::Serialize;

/// One entry of a job's `inputs`.
#[derive(Debug, Serialize)]
pub struct DeclaredInput {
    /// As written: a pattern, or `@group`
    pub entry: String,
    /// The patterns it stands for, in the order they're hashed
    pub patterns: Vec<PatternFiles>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PatternFiles {
    pub pattern: String,
    /// Files relative to the project root, sorted
    pub files: Vec<String>,
    /// Submodules it counts, each by the commit it's pinned to, sorted
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub submodules: Vec<Submodule>,
    /// The excludes that apply to it, each with the files it took out of `files` and
    /// `submodules` (#346)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub excluded: Vec<ExcludedFiles>,
}

/// An exclude and what it removed from a pattern's files.
#[derive(Debug, Clone, Serialize)]
pub struct ExcludedFiles {
    pub pattern: String,
    /// The list it was written in: `@<group>`, or `inputs` for the job's own
    pub from: String,
    /// Files and submodule paths it removed, sorted
    pub files: Vec<String>,
}

/// A submodule an input counts: its path relative to the project root, and the commit the
/// index pins it to.
#[derive(Debug, Clone, Serialize)]
pub struct Submodule {
    pub path: String,
    pub pin: String,
}
