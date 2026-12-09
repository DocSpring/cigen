//! A path through a symbolic link inside the project, named by the file it leads to.

use std::path::Path;

/// `relative` (a path in the project at `root`) as the file it leads to when a symbolic link is
/// on its way: from disk, or, where a sparse checkout left the link's target out, by walking the
/// links from git (`hashing::resolve_path`). `None` when no link is on its way, or it leads out
/// of the project (which the step reader reports).
pub(crate) fn real_path(root: &Path, relative: &str) -> Option<String> {
    // tree: the project root itself
    let root = root.canonicalize().ok()?;
    let mut prefix = std::path::PathBuf::new();
    let mut linked = false;
    for part in relative.split('/').filter(|part| !part.is_empty()) {
        prefix.push(part);
        // A link on disk, or one a sparse checkout left out.
        if crate::tree::is_link(&root, &prefix).unwrap_or(false) {
            linked = true;
            break;
        }
    }
    if !linked {
        return None;
    }
    let absolute = root.join(relative);
    // tree: where a path through a link leads
    let resolved = match absolute.canonicalize() {
        Ok(real) => real,
        Err(_) => crate::hashing::resolve_path(&root, &absolute).ok()??,
    };
    let inside = resolved.strip_prefix(&root).ok()?;
    let parts: Option<Vec<&str>> = inside
        .components()
        .map(|part| part.as_os_str().to_str())
        .collect();
    Some(parts?.join("/"))
}

/// Whether `target` (relative to `root`) is something git tracks there: a file or directory,
/// or a submodule or a path inside one, which counts by its pin even when it isn't checked out
/// (a sparse checkout's left-out submodule has no directory, so `tree::exists` says no).
pub(crate) fn tracked(root: &Path, target: &Path) -> bool {
    if crate::tree::exists(root, target).unwrap_or(false) {
        return true;
    }
    crate::pathspec::submodule_pins(root)
        .is_ok_and(|pins| pins.keys().any(|submodule| target.starts_with(submodule)))
}
