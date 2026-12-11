//! Listing files outside git, or every file under a directory: the walks over the files on
//! disk that stand in for `git ls-files` when the project isn't a git checkout.

use super::checks::invalid_glob;
use super::slash;
use anyhow::{Context, Result, bail};
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use std::path::{Path, PathBuf};

/// Every file under the directory `dir` (relative to `base_dir`; empty for the root), relative
/// to `base_dir` and sorted: tracked files in a git repository, else the files on disk. Links
/// count as files and aren't followed, as in `git ls-files`.
pub fn files_under(base_dir: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let dir_text = dir.to_string_lossy();
    let output = crate::git::command(base_dir)
        .args(["ls-files", "-z", "--"])
        .arg(if dir_text.is_empty() {
            ":(literal).".to_string()
        } else {
            format!(":(literal){dir_text}")
        })
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("running git ls-files for `{dir_text}`"))?;
    let mut files: Vec<PathBuf> = if output.status.success() {
        String::from_utf8(output.stdout)
            .context("git ls-files printed a non-UTF-8 path")?
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .collect()
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.contains("not a git repository") {
            bail!("git ls-files failed for `{dir_text}`: {}", stderr.trim());
        }
        super::gitlinks::refuse_outside_git(base_dir)?;
        let mut files = Vec::new();
        for entry in walkdir::WalkDir::new(base_dir.join(dir))
            .into_iter()
            .filter_entry(|entry| entry.file_name() != ".git")
        {
            let entry = entry.with_context(|| format!("listing files under `{dir_text}`"))?;
            if entry.file_type().is_file() || entry.path_is_symlink() {
                let relative = entry
                    .path()
                    .strip_prefix(base_dir)
                    .expect("walkdir yields paths under its root");
                files.push(relative.to_path_buf());
            }
        }
        files
    };
    files.sort();
    Ok(files)
}

/// The same globs, applied to the files on disk.
pub(super) fn files_on_disk(
    base_dir: &Path,
    pattern: &str,
    globs: &[String; 2],
) -> Result<Vec<PathBuf>> {
    let set = matcher(pattern, globs, false)?;
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(base_dir)
        .into_iter()
        .filter_entry(|entry| entry.file_name() != ".git")
    {
        let entry = entry.with_context(|| format!("listing files under {}", base_dir.display()))?;
        // git tracks a symlink as a file of its own (it never descends into one), so a link
        // counts as a file here too, whatever it points at.
        if !entry.file_type().is_file() && !entry.path_is_symlink() {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(base_dir)
            .expect("walkdir yields paths under its root");
        if set.is_match(slash(relative)) {
            files.push(relative.to_path_buf());
        }
    }
    Ok(files)
}

/// `pattern`'s globs as one matcher over `/`-separated paths, as `git ls-files` reads them;
/// `icase` ignores case.
pub(super) fn matcher(pattern: &str, globs: &[String; 2], icase: bool) -> Result<GlobSet> {
    let mut set = GlobSetBuilder::new();
    for glob in super::braces::expanded(globs)? {
        set.add(
            GlobBuilder::new(&glob)
                .literal_separator(true)
                .backslash_escape(true)
                .case_insensitive(icase)
                .build()
                .with_context(|| invalid_glob(pattern))?,
        );
    }
    set.build().with_context(|| invalid_glob(pattern))
}
