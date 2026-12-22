//! A path through a symbolic link whose target a sparse checkout left out (`bin/run.sh` with
//! `bin -> scripts`, `scripts/` left out): the disk has no file there, though CI's full checkout
//! does. A reader that names such a path rather than the file it leads to (`inputs::real_path`)
//! can't tell it from a missing file, so it's an `Unreadable` error: the job runs rather than
//! skip without it.

use super::{blobs, listed};
use anyhow::Result;
use std::path::{Path, PathBuf};

/// For `rel` (under `base`), which isn't a file on disk: an [`super::Unreadable`] error when a
/// link on its way leads it to a file git tracks that the checkout left out; else `false`.
pub(super) fn through_left_out(base: &Path, rel: &Path) -> Result<bool> {
    let parts: Vec<_> = rel.components().collect();
    let mut prefix = PathBuf::new();
    let mut linked = false;
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        prefix.push(part);
        if super::is_link(base, &prefix)? {
            linked = true;
            break;
        }
    }
    if !linked {
        return Ok(false);
    }
    // tree: the directory git is asked from, to find its repository
    let Ok(dir) = crate::tree::canonical(base) else {
        return Ok(false);
    };
    let Some(top) = listed::repository_top(&dir)? else {
        return Ok(false);
    };
    let Some(resolved) = crate::hashing::resolve_path(&top, &dir.join(rel))? else {
        return Ok(false);
    };
    let Ok(inside) = resolved.strip_prefix(&top) else {
        return Ok(false);
    };
    // tree: whether what the link leads to is on disk
    if resolved.symlink_metadata().is_ok() || !super::is_file(&top, inside)? {
        return Ok(false);
    }
    Err(blobs::unreadable(
        &rel.to_string_lossy(),
        format!(
            "it leads through a symbolic link to `{}`, which the sparse checkout left out",
            inside.display()
        ),
    ))
}
