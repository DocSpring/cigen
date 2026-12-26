//! What a job's hash covers, as `cigen explain` shows it: each declared input's files, and what
//! cigen derived.

use crate::inputs::{LOCKFILES, PACKAGE_FILES, TOOLCHAIN_PINS};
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
    /// The links to directories whose text counts with the files (#539), each as
    /// `<link> -> <text>`, sorted
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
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

#[derive(Debug, Serialize)]
pub struct DerivedInputs {
    /// Parts of the config, by label: `command:<name>`, `service:<name>`, `provider:<name>`,
    /// `package.json:packageManager`
    pub config: Vec<String>,
    pub files: Vec<DerivedFile>,
    /// Patterns of tracked files: those the job's modules contribute, and every `package.json`
    pub patterns: Vec<DerivedPattern>,
    /// For a job that lists `toolchains`: each toolchain, whether the job hashes its lockfiles and pins, and why
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub toolchains: Vec<crate::inputs::narrow::Choice>,
    /// What cigen refused in the job's steps and keys, each with where it came from and what
    /// became of it: trusted (`trust_inputs`), set aside (`strict_inputs: false`) or refused
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refusals: Vec<crate::inputs::trust::Refusal>,
    /// How each Docker build's context was read: the `.dockerignore` that narrowed it, or why
    /// its whole context counts
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub docker_contexts: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DerivedPattern {
    pub pattern: String,
    /// Why it's an input: `from a module`, `every package.json`, or one of a step's reasons
    /// (`crate::inputs::steps::step_patterns`)
    pub reason: &'static str,
    /// The step that added it, as messages name it (`` step 3 `Link gems` ``)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// Files relative to the project root, sorted
    pub files: Vec<String>,
    /// Submodules it names itself, each by its pin: a pattern cigen adds never reaches inside
    /// one
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub submodules: Vec<Submodule>,
    /// The job's modules, for a pattern from a module: explain names them beside a file an
    /// exclude covers but can't remove (#346). Not in the JSON.
    #[serde(skip)]
    pub modules: Vec<String>,
}

impl DerivedPattern {
    pub(in crate::hashing) fn new(found: PatternFiles) -> Self {
        let reason = if PACKAGE_FILES.contains(&found.pattern.as_str()) {
            "every package.json"
        } else {
            "from a module"
        };
        Self {
            pattern: found.pattern,
            reason,
            step: None,
            files: found.files,
            submodules: found.submodules,
            modules: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DerivedFile {
    pub path: String,
    /// Why it's an input: `toolchain pin`, `lockfile`, `submodule pin`, `named in a step`,
    /// `compiled in` or `loaded`
    pub reason: &'static str,
    /// For a file compiled in (#554): the Rust source that includes it; for a file loaded (#631):
    /// the Ruby or shell file that loads it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

impl DerivedFile {
    /// The file at `path`, one of a job's derived files; `submodules` are the project's.
    pub(in crate::hashing) fn new(path: String, submodules: &[String]) -> Self {
        // A pin in a step's directory (`mobile/mise.toml`, #701) is a pin too.
        let name = path.rsplit('/').next().unwrap_or(&path);
        let reason = if path == ".gitmodules" && !submodules.is_empty() {
            "submodule settings"
        } else if submodules.contains(&path) {
            // A step named a path inside it, or the checkout brought it in (`submodules: true`).
            "submodule pin"
        } else if TOOLCHAIN_PINS.contains(&name) {
            "toolchain pin"
        } else if LOCKFILES.contains(&path.as_str()) {
            "lockfile"
        } else {
            "named in a step"
        };
        Self {
            path,
            reason,
            by: None,
        }
    }
}
