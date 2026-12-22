//! Loading the blobs a sparse checkout left out before they're read, many in one fetch rather
//! than one each.

use super::{entry, index, listed, objects};
use anyhow::Result;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Gets ready to read `rels` (relative to `base`): every blob a sparse checkout left out among
/// them, read in one `git cat-file --batch`, and the ones a partial clone lacks fetched in one
/// fetch. A read of each afterwards runs no git. Nothing to do outside git, or with nothing left
/// out; a blob the fetch can't get fails only the read that needs it.
pub fn prefetch(base: &Path, rels: &[PathBuf]) -> Result<()> {
    load_left_out(base, rels, |record| {
        record.mode.starts_with("100") || record.mode == "120000"
    })
}

/// Gets ready to hash `rels` (relative to `base`) in a sparse checkout: the blobs of the links it
/// left out among them, whose text hashing reads, in one fetch. A file's own blob isn't needed:
/// it hashes by its object ID. Without this each left-out link fetched its own blob (seven fetches for Vite's
/// lint job). A blob the fetch can't get fails only the read that needs it.
pub fn prefetch_links(base: &Path, rels: &[PathBuf]) -> Result<()> {
    load_left_out(base, rels, |record| record.mode == "120000")
}

/// Loads the blobs of the entries among `rels` a sparse checkout left out that `wanted` keeps, in
/// one `cat-file --batch` and at most one fetch.
fn load_left_out(
    base: &Path,
    rels: &[PathBuf],
    wanted: impl Fn(&index::Record) -> bool,
) -> Result<()> {
    // tree: the directory git is asked from, to name the paths from the top level
    let Ok(dir) = crate::tree::canonical(base) else {
        return Ok(());
    };
    let Some(top) = listed::repository_top(&dir)? else {
        return Ok(());
    };
    let records = index::records(&top)?;
    // tree: whether a skip-worktree file is on disk
    let left_out = |name: &str, record: &index::Record| {
        record.skip_worktree && top.join(name).symlink_metadata().is_err()
    };
    let mut oids = BTreeSet::new();
    for rel in rels {
        let Some(name) =
            entry::output_name(&top, &dir.join(rel)).and_then(|name| String::from_utf8(name).ok())
        else {
            continue;
        };
        let Some(record) = records.get(&name) else {
            continue;
        };
        if wanted(record) && left_out(&name, record) {
            oids.insert(record.oid.clone());
        }
    }
    if !oids.is_empty() {
        objects::load(&top, &oids)?;
    }
    Ok(())
}
