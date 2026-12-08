//! The index of a repository, read once with `git ls-files -s -v` and kept while the index file
//! doesn't change: a sparse checkout's reads (a mode and an object ID per left-out file) cost no
//! git process each. Replay checks other commits out in the same process, so the index file's
//! size and modification time are part of the key.

use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// One path in the index.
#[derive(Debug, Clone)]
pub struct Record {
    pub mode: String,
    pub oid: String,
    /// `S` (or `s`): git is told the file is absent from the disk on purpose.
    pub skip_worktree: bool,
    /// The path has unmerged stages (a merge conflict), so no one blob stands for it.
    pub conflicted: bool,
}

pub type Records = Arc<BTreeMap<String, Record>>;

type Stamp = (u64, Option<SystemTime>);

/// Each repository's index file, by top level.
static INDEX_FILES: Mutex<BTreeMap<PathBuf, PathBuf>> = Mutex::new(BTreeMap::new());

/// Each repository's records, by top level, with the index file's stamp they were read at.
static READ: Mutex<BTreeMap<PathBuf, (Stamp, Records)>> = Mutex::new(BTreeMap::new());

/// The index of the repository whose top level is `top`, by path from the top level.
pub fn records(top: &Path) -> Result<Records> {
    let file = index_file(top)?;
    // tree: the index file's size and time, so a changed index is read again
    let stamp = std::fs::metadata(&file)
        .map(|metadata| (metadata.len(), metadata.modified().ok()))
        .unwrap_or((0, None));
    if let Some((at, records)) = READ.lock().ok().and_then(|read| read.get(top).cloned())
        && at == stamp
    {
        return Ok(records);
    }
    let records = Arc::new(read(top)?);
    if let Ok(mut read) = READ.lock() {
        read.insert(top.to_path_buf(), (stamp, records.clone()));
    }
    Ok(records)
}

fn index_file(top: &Path) -> Result<PathBuf> {
    if let Some(file) = INDEX_FILES
        .lock()
        .ok()
        .and_then(|files| files.get(top).cloned())
    {
        return Ok(file);
    }
    let output = crate::git::command(top)
        .args(["rev-parse", "--path-format=absolute", "--git-path", "index"])
        .output()
        .context("running git rev-parse --git-path index")?;
    if !output.status.success() {
        bail!(
            "git rev-parse --git-path index failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let file = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    if let Ok(mut files) = INDEX_FILES.lock() {
        files.insert(top.to_path_buf(), file.clone());
    }
    Ok(file)
}

fn read(top: &Path) -> Result<BTreeMap<String, Record>> {
    let output = crate::git::command(top)
        .args(["ls-files", "-s", "-v", "-z"])
        .env("LC_ALL", "C")
        .output()
        .context("running git ls-files -s -v")?;
    if !output.status.success() {
        bail!(
            "git ls-files -s -v failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut records: BTreeMap<String, Record> = BTreeMap::new();
    for line in output.stdout.split(|byte| *byte == 0) {
        // `<tag> <mode> <oid> <stage>\t<path>`; a name that isn't UTF-8 is never asked about.
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        let Some((fields, path)) = line.split_once('\t') else {
            continue;
        };
        let mut fields = fields.split(' ');
        let (Some(tag), Some(mode), Some(oid), Some(stage)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let conflicted = stage != "0";
        records
            .entry(path.to_string())
            .and_modify(|record| record.conflicted |= conflicted)
            .or_insert_with(|| Record {
                mode: mode.to_string(),
                oid: oid.to_string(),
                skip_worktree: tag.eq_ignore_ascii_case("S"),
                conflicted,
            });
    }
    Ok(records)
}
