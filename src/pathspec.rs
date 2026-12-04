//! Which project files a glob matches. Every glob cigen hashes (a job's `inputs`, a group's,
//! a module's, `cigen hash --pattern`) is matched here, so they all mean the same thing:
//!
//! - `*` and `?` match within one path component: `*.md` is the Markdown files at the root.
//! - `**/` matches zero or more directories: `**/*.md` includes `README.md`, and
//!   `docs/**/*.md` includes `docs/a.md`.
//! - A path with no wildcards matches that file, or every file under that directory.
//!
//! In a git repository only tracked files count (`git ls-files` with `:(glob)` pathspec magic,
//! which gives exactly these rules). Outside one, the same rules are applied to the files on
//! disk. Matching too little is a false skip, so both paths are tested against each other
//! (`tests/glob_inputs.rs`).

use anyhow::{Context, Result, bail};
use globset::GlobBuilder;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The files under `base_dir` that `pattern` matches, relative to `base_dir` and sorted.
pub fn list_files(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    let mut files = match tracked_files(base_dir, pattern)? {
        Some(files) => files,
        None => files_on_disk(base_dir, pattern)?,
    };
    files.sort();
    files.dedup();
    Ok(files)
}

/// `git ls-files` with glob magic, or `None` when `base_dir` isn't in a git repository.
fn tracked_files(base_dir: &Path, pattern: &str) -> Result<Option<Vec<PathBuf>>> {
    let output = Command::new("git")
        .args(["ls-files", "-z", "--"])
        .arg(format!(":(glob){pattern}"))
        // Untranslated, so "not a git repository" can be recognised.
        .env("LC_ALL", "C")
        .current_dir(base_dir)
        .output()
        .with_context(|| format!("running git ls-files for the glob `{pattern}`"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not a git repository") {
            return Ok(None);
        }
        bail!(
            "git ls-files failed for the glob `{pattern}`: {}",
            stderr.trim()
        );
    }
    let stdout =
        String::from_utf8(output.stdout).context("git ls-files printed a non-UTF-8 path")?;
    Ok(Some(
        stdout
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .collect(),
    ))
}

fn has_wildcard(pattern: &str) -> bool {
    pattern.contains(['*', '?', '['])
}

/// The same rules as `:(glob)`, applied to the files on disk.
fn files_on_disk(base_dir: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    let glob = GlobBuilder::new(pattern)
        .literal_separator(true)
        .backslash_escape(true)
        .build()
        .with_context(|| format!("`{pattern}` isn't a valid glob"))?
        .compile_matcher();
    let literal = Path::new(pattern.trim_end_matches('/'));
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(base_dir)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != ".git")
    {
        let entry = entry.with_context(|| format!("listing files under {}", base_dir.display()))?;
        if !entry.file_type().is_file() {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(base_dir)
            .expect("walkdir yields paths under its root");
        let matched = if has_wildcard(pattern) {
            glob.is_match(relative)
        } else {
            relative.starts_with(literal)
        };
        if matched {
            files.push(relative.to_path_buf());
        }
    }
    Ok(files)
}
