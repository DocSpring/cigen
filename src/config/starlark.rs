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
use std::path::{Path, PathBuf};

/// One `cigen.*` call: a value for the key at `path`, and where it was made.
#[derive(Debug, Clone, PartialEq)]
pub struct Registration {
    pub path: Vec<String>,
    pub value: serde_yaml::Value,
    pub file: PathBuf,
    /// 1-based
    pub line: Option<usize>,
}

/// What the `.star` files of `dir` (a `.cigen/` directory) register, in order: nothing, without
/// starting the evaluator, when there's no `.star` file.
pub fn evaluate(dir: &Path) -> Result<Vec<Registration>, ConfigError> {
    evaluate_with(
        dir,
        &crate::plugin::dir().join(crate::plugin::starlark_binary()),
    )
}

/// [`evaluate`] with the evaluator at `binary`.
pub fn evaluate_with(dir: &Path, binary: &Path) -> Result<Vec<Registration>, ConfigError> {
    let entries = entries(dir)?;
    let Some(first) = entries.first() else {
        return Ok(Vec::new());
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
    session::run(binary, dir, &entries)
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
        if path.extension().is_some_and(|ext| ext == "star") && path.is_file() {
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
        let expected = format!("\nversion = \"{}\"\n", env!("CARGO_PKG_VERSION"));
        assert!(
            manifest.contains(&expected),
            "crates/cigen-starlark/Cargo.toml has another version"
        );
    }
}
