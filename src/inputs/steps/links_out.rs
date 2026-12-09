//! Whether a path a step names goes through a symbolic link out of the project, or into a
//! submodule.

use std::path::Path;

/// The first symbolic link on the way to `relative` (a path in the project) that leads out of
/// `root`, or nowhere.
pub(super) fn link_out_of(root: &std::path::Path, relative: &str) -> Option<String> {
    let mut prefix = std::path::PathBuf::new();
    for part in relative.split('/').filter(|part| !part.is_empty()) {
        prefix.push(part);
        let path = root.join(&prefix);
        // tree: whether a path the checkout has is a symbolic link
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return None;
        };
        // tree: the metadata just read, of a path the checkout has
        if meta.file_type().is_symlink() {
            // A link git ignores isn't in CI's checkout; one cigen can't ask about counts as
            // one out.
            match crate::tree::entry(root, &prefix) {
                Ok(crate::tree::Entry::Ignored) => return None,
                Ok(_) => {}
                Err(_) => return Some(prefix.to_string_lossy().into_owned()),
            }
            // tree: where a tracked link leads
            let inside = match (path.canonicalize(), root.canonicalize()) {
                (Ok(target), Ok(root)) => target.starts_with(root),
                // Its target isn't on disk: a sparse checkout left it out, or it doesn't exist.
                // Walked from git as a full checkout would follow it, it's inside when it leads
                // to something git tracks there.
                (Err(_), Ok(root)) => crate::hashing::resolve_path(&root, &root.join(&prefix))
                    .ok()
                    .flatten()
                    .and_then(|target| target.strip_prefix(&root).ok().map(Path::to_path_buf))
                    .is_some_and(|target| crate::inputs::real_path::tracked(&root, &target)),
                _ => false,
            };
            if !inside {
                return Some(prefix.to_string_lossy().into_owned());
            }
        }
    }
    None
}

impl super::Walk<'_> {
    /// The submodule `relative` is, or is inside, if any.
    pub(super) fn submodule_holding(&self, relative: &str) -> Option<String> {
        self.submodules
            .iter()
            .find(|submodule| {
                relative
                    .strip_prefix(submodule.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
            .cloned()
    }
}
