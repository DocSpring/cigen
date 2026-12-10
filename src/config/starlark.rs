//! Project code at generate time: the `.star` files of a `.cigen/` config (#648).
//!
//! YAML stays data; code lives only in `.star` files, and each top-level `.cigen/*.star` is an
//! entry point. `cigen-starlark`, a binary that ships beside cigen, evaluates them: its
//! dependencies stay out of cigen's build (tests/serde_json_features.rs). cigen starts it, checks
//! it's the same version, sends it the entries, and answers what it asks for: the text of a
//! `.star` file in the config directory, the project's tracked files for `repo.*`, and YAML read
//! the way config files are. What comes back is the config they register, each piece with the
//! file and line that made it.

mod protocol;
mod repo;
mod session;

use super::code::ErrorCode;
use super::error::ConfigError;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One `cigen.*` call: a value for the key at `path`, and where it was made.
#[derive(Debug, Clone, PartialEq)]
pub struct Registration {
    pub path: Vec<String>,
    pub value: serde_yaml::Value,
    pub file: PathBuf,
    /// 1-based
    pub line: Option<usize>,
}

/// What the `.star` files registered, and everything they read to do it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Evaluation {
    pub registrations: Vec<Registration>,
    pub reads: Reads,
}

/// Every answer cigen gave the evaluator: what the config was built from. Paths are as the
/// `.star` files asked for them; a file's text is its SHA-256, in hex.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reads {
    /// The `.star` files evaluated, entries and helpers, from the config directory
    pub star_files: BTreeMap<String, String>,
    /// `repo.read`'s files, from the project
    pub files: BTreeMap<String, String>,
    /// `repo.exists`'s answers
    pub exists: BTreeMap<String, bool>,
    /// `repo.glob`'s patterns and the files each matched
    pub globs: BTreeMap<String, Vec<String>>,
}

/// How long cigen waits for any one message from the evaluator before stopping it. Evaluation
/// takes milliseconds, and the tick budget bounds it, so only a stuck evaluator gets near this.
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// What the `.star` files of `dir` (a `.cigen/` directory) register, in order: nothing, without
/// starting the evaluator, when there's no `.star` file.
pub fn evaluate(dir: &Path) -> Result<Evaluation, ConfigError> {
    evaluate_with(
        dir,
        &crate::plugin::dir().join(crate::plugin::starlark_binary()),
    )
}

/// [`evaluate`] with the evaluator at `binary`.
pub fn evaluate_with(dir: &Path, binary: &Path) -> Result<Evaluation, ConfigError> {
    evaluate_within(dir, binary, TIMEOUT)
}

/// [`evaluate_with`], waiting at most `timeout` for each message (tests use a short one).
pub fn evaluate_within(
    dir: &Path,
    binary: &Path,
    timeout: Duration,
) -> Result<Evaluation, ConfigError> {
    let entries = entries(dir)?;
    let Some(first) = entries.first() else {
        return Ok(Evaluation::default());
    };
    if !binary.is_file() {
        return Err(ConfigError::new(
            ErrorCode::StarlarkError,
            format!(
                "cigen-starlark evaluates `.star` files, and there's no {}",
                binary.display()
            ),
        )
        .in_file(&dir.join(first))
        .suggest(
            "Install cigen from its release archive, which holds cigen-starlark beside cigen \
             (install.sh installs both), or set CIGEN_PLUGIN_DIR to the directory that holds it.",
        ));
    }
    session::run(binary, dir, &entries, timeout)
}

/// The names of the top-level `.star` files of `dir`, sorted.
fn entries(dir: &Path) -> Result<Vec<String>, ConfigError> {
    let read_error = |error: std::io::Error| {
        ConfigError::new(ErrorCode::Unreadable, format!("can't read it: {error}")).in_file(dir)
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "star") {
            continue;
        }
        if path.symlink_metadata().is_ok_and(|meta| meta.is_symlink()) {
            return Err(ConfigError::new(
                ErrorCode::StarlarkError,
                "this `.star` entry is a link: each entry is a file of its own in the config \
                 directory",
            )
            .in_file(&path)
            .suggest(
                "Move the file here, or load the code it holds from a real entry with `load()`.",
            ));
        }
        if path.is_file() {
            files.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    /// cigen refuses a `cigen-starlark` of any other version, so the two are released together.
    #[test]
    fn cigen_starlark_has_cigens_version() {
        let manifest = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/crates/cigen-starlark/Cargo.toml"
        ))
        .unwrap();
        // By line, since a Windows checkout may end them with CRLF.
        let expected = format!("version = \"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(
            manifest.lines().any(|line| line.trim_end() == expected),
            "crates/cigen-starlark/Cargo.toml has another version"
        );
    }
}
