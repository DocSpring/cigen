//! Where a link points when its target doesn't exist, as in a submodule that isn't checked out,
//! or in a sparse checkout that left the link or what it goes through off the disk.

use anyhow::Result;
use std::path::{Path, PathBuf};

/// Where the link at `absolute` points when that doesn't exist: the path walked one component
/// at a time, each link expanded whether its own target exists or not (a link to a link into a
/// submodule that isn't checked out), and `..` taken from where the walk is, as the kernel does.
/// A link is read from disk, or inside the repository at `root` from git when a sparse checkout
/// left it out ([`read_link`]). `None` past 40 links (a loop).
pub(super) fn lexical_target(root: &Path, absolute: &Path) -> Result<Option<PathBuf>> {
    Ok(walk(root, absolute)?.map(|(target, _)| target))
}

/// A link's text: from disk, or for a tracked link a sparse checkout left out of the repository
/// at `root`, from git. `None` for anything that isn't a link.
pub(super) fn read_link(root: &Path, path: &Path) -> Result<Option<PathBuf>> {
    // tree: whether the path is a link on disk, and its text
    if let Ok(metadata) = path.symlink_metadata() {
        return Ok(metadata
            .file_type()
            .is_symlink()
            .then(|| std::fs::read_link(path).ok())
            .flatten());
    }
    match path.strip_prefix(root) {
        Ok(inside) if !inside.as_os_str().is_empty() => crate::tree::link_text(root, inside),
        _ => Ok(None),
    }
}

/// [`lexical_target`], and every path the walk went through on the way, links expanded.
pub(super) fn walk(root: &Path, absolute: &Path) -> Result<Option<(PathBuf, Vec<PathBuf>)>> {
    use std::collections::VecDeque;
    use std::path::Component;
    // Each component owned, so a link's text can be put in front of the rest.
    let parts = |path: &Path| -> Vec<PathBuf> {
        path.components()
            .map(|part| PathBuf::from(part.as_os_str()))
            .collect()
    };
    let mut pending: VecDeque<PathBuf> = parts(absolute).into();
    let mut walked = PathBuf::new();
    let mut through = Vec::new();
    let mut links = 0;
    while let Some(part) = pending.pop_front() {
        match part.components().next() {
            Some(Component::ParentDir) => {
                walked.pop();
            }
            Some(Component::Normal(name)) => {
                let next = walked.join(name);
                let Some(text) = read_link(root, &next)? else {
                    through.push(next.clone());
                    walked = next;
                    continue;
                };
                links += 1;
                if links > 40 {
                    return Ok(None);
                }
                for part in parts(&text).into_iter().rev() {
                    pending.push_front(part);
                }
            }
            Some(Component::CurDir) | None => {}
            // A Windows prefix starts the walk over: an absolute link.
            Some(Component::Prefix(_)) => walked = part,
            // So does the root, under the prefix the walk is on, if any.
            Some(Component::RootDir) => {
                let prefix: PathBuf = walked
                    .components()
                    .take_while(|part| matches!(part, Component::Prefix(_)))
                    .collect();
                walked = prefix.join(part);
            }
        }
    }
    Ok(Some((walked, through)))
}
