//! Whether a local action's files may reach outside its directory.

use super::action;
use anyhow::Result;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Why a text file in the action directory `relative` (under the project `root`), links
/// followed, may reach outside it (`action::file_escapes`). `metadata` names the action.yml
/// read, which isn't checked again as text. Any file but a shell script or a `Dockerfile` makes
/// the action unhashable. The files are those CI's checkout has (`crate::tree`): an ignored one
/// (a `debug.log`, an ignored `node_modules/`) isn't there, so it can't make the action
/// unhashable either.
pub(super) fn files_escape(root: &Path, relative: &str, metadata: &str) -> Result<Option<String>> {
    let dir = root.join(relative);
    let mut files = Vec::new();
    let mut seen = BTreeSet::new();
    if let Some(why) = collect(root, Path::new(relative), &mut seen, &mut files)? {
        return Ok(Some(why));
    }
    files.sort();
    files.dedup();
    for (path, shown) in files {
        if shown == Path::new(relative).join(metadata) {
            continue;
        }
        let file = shown
            .strip_prefix(relative)
            .unwrap_or(&shown)
            .to_string_lossy()
            .replace('\\', "/");
        let bytes = crate::tree::read(root, &path)?.unwrap_or_default();
        let Some(text) = action::readable(&root.join(&path), &bytes) else {
            return Ok(Some(format!(
                "has a file, `{file}`, that isn't a shell script cigen can read for paths \
                 (only `action.yml`, `.sh` or `sh`/`bash` scripts and a `Dockerfile` are)"
            )));
        };
        if action::file_escapes(&text, &dir) {
            return Ok(Some(format!(
                "has a file, `{file}`, that computes a path (`..`, `$0`, `BASH_SOURCE`, …) or \
                 uses its action path other than as a literal file under it"
            )));
        }
    }
    Ok(None)
}

/// Every file under `dir` (relative to `root`) CI's checkout has, as (where it is, where it
/// shows under the action directory), following links to directories once each. A link
/// cigen can't follow, or one that leaves the project, is a reason the action is unhashable.
fn collect(
    root: &Path,
    dir: &Path,
    seen: &mut BTreeSet<PathBuf>,
    files: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<Option<String>> {
    // tree: the project root itself, to keep links inside it
    let Ok(project) = std::fs::canonicalize(root) else {
        return Ok(Some("holds a link cigen can't follow".into()));
    };
    for path in crate::tree::files_under(root, dir)? {
        let full = root.join(&path);
        if crate::tree::is_dir(root, &path)? {
            // A link to a directory: walk where it leads, once.
            // tree: where a tracked link to a directory leads
            let Ok(target) = std::fs::canonicalize(&full) else {
                return Ok(Some("holds a link cigen can't follow".into()));
            };
            let Ok(inside) = target.strip_prefix(&project) else {
                return Ok(Some("holds a link that leads out of the repository".into()));
            };
            if seen.insert(target.clone()) {
                let mut under = Vec::new();
                if let Some(why) = collect(root, inside, seen, &mut under)? {
                    return Ok(Some(why));
                }
                for (at, _) in under {
                    let shown = path.join(at.strip_prefix(inside).unwrap_or(&at));
                    files.push((at, shown));
                }
            }
            continue;
        }
        files.push((path.clone(), path));
    }
    Ok(None)
}
