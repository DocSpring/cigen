//! [`files_under`]: the files a directory holds as CI's checkout has them.

use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Each directory's listing, by the directory git ran in and the directory listed, held while
/// the files can't change (`crate::pathspec::Snapshot`).
type Memo = HashMap<(PathBuf, PathBuf), Vec<PathBuf>>;

const NAME: &str = "files_under";

/// Every file under the directory `dir` (relative to `base`), relative to `base` and sorted: in
/// a git repository the tracked ones on disk and the untracked ones it doesn't ignore, else those
/// on disk. A tracked file deleted from disk (not yet staged) is left out, as hashing leaves it
/// out; one a sparse checkout left off the disk (skip-worktree) is listed, and read from git.
///
/// Inside a snapshot each directory is listed once: every `rake` step runs one search for the
/// env-file writers, which lists `rakelib` and `lib/tasks` each time, and each `git ls-files`
/// reads the whole index (3.7 MB on Discourse: 813 of `cigen generate`'s 822 git calls).
pub fn files_under(base: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let key = (base.to_path_buf(), dir.to_path_buf());
    let kept = crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.get(&key).cloned());
    if let Some(Some(files)) = kept {
        return Ok(files);
    }
    let files = read(base, dir)?;
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.insert(key, files.clone()));
    Ok(files)
}

/// [`files_under`], from git.
fn read(base: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let dir_text = dir.to_string_lossy();
    let output = crate::git::command(base)
        .args([
            "ls-files",
            "-z",
            "-v",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
        ])
        .arg(if dir_text.is_empty() {
            ":(literal).".to_string()
        } else {
            format!(":(literal){dir_text}")
        })
        .env("LC_ALL", "C")
        .output()
        .with_context(|| format!("running git ls-files for `{dir_text}`"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not a git repository") || stderr.contains("outside repository") {
            return crate::pathspec::files_under(base, dir);
        }
        bail!("git ls-files failed for `{dir_text}`: {}", stderr.trim());
    }
    let mut files = Vec::new();
    // `<tag> <path>`: `?` for an untracked file, `S` (or `s`) for skip-worktree.
    for line in String::from_utf8(output.stdout)
        .context("git ls-files printed a non-UTF-8 path")?
        .split('\0')
    {
        let Some((tag, path)) = line.split_once(' ') else {
            continue;
        };
        let path = PathBuf::from(path);
        // tree: whether a tracked file is still on disk
        if tag != "?" && base.join(&path).symlink_metadata().is_err() {
            // A sparse checkout's file is in CI's checkout, and read from git; one simply
            // deleted isn't.
            if !tag.eq_ignore_ascii_case("S") {
                continue;
            }
        }
        files.push(path);
    }
    files.sort();
    files.dedup();
    Ok(files)
}
