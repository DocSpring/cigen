//! A path through a symbolic link inside the project, named by the file it leads to.

use std::path::Path;

/// `relative` (a path in the project at `root`) as the file it leads to when a symbolic link is
/// on its way: from disk, or, where a sparse checkout left the link's target out, by walking the
/// links from git (`hashing::resolve_path`). `None` when no link is on its way, or it leads out
/// of the project (which the step reader reports).
pub(crate) fn real_path(root: &Path, relative: &str) -> Option<String> {
    // Inside a snapshot, each path is resolved once (#950).
    type Memo = std::collections::HashMap<(std::path::PathBuf, String), Option<String>>;
    const NAME: &str = "inputs::real_path";
    let key = (root.to_path_buf(), relative.to_string());
    let known = crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.get(&key).cloned());
    if let Some(Some(known)) = known {
        return known;
    }
    let found = read_real_path(root, relative);
    crate::pathspec::snapshot_memo(NAME, |memo: &mut Memo| memo.insert(key, found.clone()));
    found
}

/// [`real_path`], read from the tree.
fn read_real_path(root: &Path, relative: &str) -> Option<String> {
    // tree: the project root itself
    let root = crate::tree::canonical(root).ok()?;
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
    let resolved = match crate::tree::canonical(&absolute) {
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

#[cfg(test)]
mod tests {
    /// A snapshot remembers where a path leads only while it lives: the next run, with the link
    /// changed, sees the new target (#950). Symbolic links need unix.
    #[cfg(unix)]
    #[test]
    fn the_next_run_sees_a_changed_link() {
        use super::real_path;
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("one")).unwrap();
        std::fs::create_dir_all(root.join("two")).unwrap();
        std::fs::create_dir_all(root.join("plain")).unwrap();
        symlink("one", root.join("linked")).unwrap();
        let first = {
            let _snapshot = crate::pathspec::Snapshot::begin();
            let first = real_path(root, "linked/x");
            // Asked again in the same run, the remembered answer.
            assert_eq!(real_path(root, "linked/x"), first);
            (first, real_path(root, "plain/x"))
        };
        assert_eq!(first, (Some("one/x".to_string()), None));
        std::fs::remove_file(root.join("linked")).unwrap();
        symlink("two", root.join("linked")).unwrap();
        std::fs::remove_dir(root.join("plain")).unwrap();
        symlink("one", root.join("plain")).unwrap();
        let second = {
            let _snapshot = crate::pathspec::Snapshot::begin();
            (real_path(root, "linked/x"), real_path(root, "plain/x"))
        };
        assert_eq!(
            second,
            (Some("two/x".to_string()), Some("one/x".to_string()))
        );
    }
}
