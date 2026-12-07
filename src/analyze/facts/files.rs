//! Reading `.github/workflows` from disk, whatever git tracks (a new workflow counts before
//! it's added), and safely: the repository is untrusted input. Only regular files under the
//! root are read (a link could point outside it, or at `/dev/zero`), at most [`MAX_BYTES`] each,
//! as UTF-8. Anything else is listed as unreadable, with why.

use anyhow::{Context, Result};
use std::path::Path;

/// GitHub refuses workflow files much past this; reading more is only a way to run out of
/// memory.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// A workflow file cigen couldn't read, and why: GitHub can't either, or cigen won't.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Unreadable {
    pub file: String,
    pub error: String,
}

/// A workflow file's path (`/`-separated, from the root) and its text.
pub type FileText = (String, String);

/// Each workflow file's path and text, sorted, and those it couldn't read.
pub fn workflow_texts(root: &Path) -> Result<(Vec<FileText>, Vec<Unreadable>)> {
    let mut texts = Vec::new();
    let mut unreadable = Vec::new();
    let dir = root.join(".github/workflows");
    if !dir.exists() {
        return Ok((texts, unreadable));
    }
    let real_root = root
        .canonicalize()
        .with_context(|| format!("resolving {}", root.display()))?;
    let inside = dir
        .canonicalize()
        .is_ok_and(|real| real.starts_with(&real_root));
    let mut names: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&dir).with_context(|| format!("listing {}", dir.display()))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".yml") || name.ends_with(".yaml") {
            names.push(name);
        }
    }
    names.sort();
    for name in names {
        // A hidden character in a name would reach the terminal raw, a newline or U+2028
        // would forge a diff's headers (`+++ b/...`), and a bidi override reverses what a
        // reader sees: cigen neither reads nor writes such a file.
        if name.chars().any(super::super::text::hidden) {
            unreadable.push(Unreadable {
                file: format!(".github/workflows/{}", super::super::text::escape(&name)),
                error: "its name has a hidden character (a newline, an escape, a bidi override, a \
                        zero-width or line separator): rename it"
                    .into(),
            });
            continue;
        }
        let file = format!(".github/workflows/{name}");
        match read_one(&dir.join(&name), inside) {
            Ok(text) => texts.push((file, text)),
            Err(error) => unreadable.push(Unreadable { file, error }),
        }
    }
    Ok((texts, unreadable))
}

fn read_one(path: &Path, inside: bool) -> Result<String, String> {
    if !inside {
        return Err(
            ".github/workflows isn't inside the repository (a link points out of it)".into(),
        );
    }
    let meta =
        std::fs::symlink_metadata(path).map_err(|error| format!("can't read it: {error}"))?;
    if !meta.file_type().is_file() {
        return Err(
            "it isn't a regular file (a link, or a device): cigen reads only regular files".into(),
        );
    }
    // Opened without following a link, in case one was swapped in since the check, and read
    // up to the size limit.
    let bytes = super::super::safe_file::read(path, MAX_BYTES)?;
    String::from_utf8(bytes).map_err(|_| "it isn't UTF-8 text".to_string())
}

/// Whether `file` (from the root) is a workflow cigen may write: a regular file inside the
/// root, as [`workflow_texts`] reads them.
pub fn writable(root: &Path, file: &str) -> bool {
    let path = root.join(file);
    let real_root = root.canonicalize().ok();
    let real = path.parent().and_then(|dir| dir.canonicalize().ok());
    matches!((real_root, real), (Some(root), Some(dir)) if dir.starts_with(&root))
        && std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file())
}

#[cfg(test)]
mod tests {
    use super::writable;

    /// cigen writes only a regular file inside the root: never through a link, or into a
    /// directory a link leads to.
    #[cfg(unix)]
    #[test]
    fn only_a_regular_file_inside_the_root_is_writable() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let workflows = root.path().join(".github/workflows");
        std::fs::create_dir_all(&workflows).unwrap();
        std::fs::write(workflows.join("ci.yml"), "on: push\n").unwrap();
        std::fs::write(outside.path().join("x.yml"), "on: push\n").unwrap();
        std::os::unix::fs::symlink(outside.path().join("x.yml"), workflows.join("link.yml"))
            .unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join(".github/out")).unwrap();
        assert!(writable(root.path(), ".github/workflows/ci.yml"));
        assert!(!writable(root.path(), ".github/workflows/link.yml"));
        assert!(!writable(root.path(), ".github/out/x.yml"));
        assert!(!writable(root.path(), ".github/workflows/missing.yml"));
    }
}
