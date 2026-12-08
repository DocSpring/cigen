//! What a local action's metadata reaches through its action path. The runner sets the action
//! path to the action's own directory, so a plain spelling of it is placed there in one form
//! only: followed by `/` and a literal path that a shell runs, it names that file, and from a
//! step's `run:` it may climb with `..` to a file elsewhere in the project
//! (`sh "$GITHUB_ACTION_PATH/../shared/s.sh"`). A path that leaves the project, or a mention
//! placed any other way (`cd "$GITHUB_ACTION_PATH"`, an assignment, another spelling), makes the
//! action unhashable.

use super::{MENTION, PATH_COMPUTED, PLAIN, literal_file, position};
use once_cell::sync::Lazy;
use regex::Regex;
use std::path::{Component, Path, PathBuf};

/// Shell expansions that compute a path from a variable, beyond `PATH_COMPUTED`'s: `${X/a/b}`,
/// `${X:offset}` (not `${X:-default}` and its kin) and `${!X}`.
static EXPANSION_COMPUTED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\$\{[A-Za-z_][A-Za-z0-9_]*(?:/|:[^-=?+}])|\$\{!").expect("a valid regex")
});

/// What `runs` (the steps' `run:` texts) and `others` (every other key and string of the
/// metadata) reach through the action path, or None when a mention can't be placed inside
/// `root`. A file outside the action directory `dir` is reached only from a `run:` text. Placed
/// spans are blanked, and nothing in the rest may mention the action path or compute a path.
pub(super) fn reached(
    runs: &[String],
    others: &[String],
    dir: &Path,
    root: &Path,
) -> Option<Vec<PathBuf>> {
    if !runs.iter().chain(others).any(|text| MENTION.is_match(text)) {
        return Some(Vec::new());
    }
    let root = std::fs::canonicalize(root).ok()?; // tree: the project root itself
    let dir = &std::fs::canonicalize(dir).ok()?; // tree: the action directory itself
    let mut files = Vec::new();
    let mut rest = String::new();
    for (text, run) in runs
        .iter()
        .map(|text| (text, true))
        .chain(others.iter().map(|text| (text, false)))
    {
        rest.push_str(&place(text, run, dir, &root, &mut files)?);
        rest.push('\n');
    }
    // Any mention left is one placed neither way (another spelling, more in the same word).
    let computed = PATH_COMPUTED.is_match(&rest) || EXPANSION_COMPUTED.is_match(&rest);
    (!MENTION.is_match(&rest) && !computed).then_some(files)
}

/// `text` with each placed mention (and the path it names) blanked, pushing the files outside
/// `dir` it reaches to `files`; None when a placed path leaves `root`.
fn place(
    text: &str,
    run: bool,
    dir: &Path,
    root: &Path,
    files: &mut Vec<PathBuf>,
) -> Option<String> {
    let mut out = text.to_string();
    for found in PLAIN.find_iter(text) {
        let (start, end) = (found.start(), found.end());
        let Some(path) = literal_file(text, start, end) else {
            continue;
        };
        let target = inside(&dir.join(path), root)?;
        // A file CI's checkout doesn't have (an ignored one) leaves the mention unplaced.
        let placed = crate::tree::is_file(root, &target).unwrap_or(false);
        if !placed || !position::run_as_shell(text, start, path, dir) {
            continue;
        }
        if !target.starts_with(dir) {
            // Only a step's own text runs a file; elsewhere (`env:`, `with:`) it stays a mention.
            if !run {
                continue;
            }
            files.push(target);
        }
        blank(&mut out, start..end + 1 + path.len());
    }
    Some(out)
}

/// `path` as the kernel reaches it (links followed, `..` from where they lead), if it's inside
/// `root`; a path that doesn't exist resolves as far as it does. None when it leaves `root`.
fn inside(path: &Path, root: &Path) -> Option<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut missing = Vec::new();
    let resolved = loop {
        // tree: where a path the kernel reaches leads, links followed
        match std::fs::canonicalize(&existing) {
            Ok(real) => break real,
            Err(_) => {
                missing.push(existing.file_name()?.to_os_string());
                existing = existing.parent()?.to_path_buf();
            }
        }
    };
    // What's missing is read by name: a `..` in it climbs from the real directory.
    let mut resolved = resolved;
    for part in missing.iter().rev() {
        if part == ".." {
            resolved.pop();
        } else if part != "." {
            resolved.push(part);
        }
    }
    resolved.starts_with(root).then_some(resolved)
}

/// `file` (absolute, inside `root`) as git names it from `root`: its parts joined by `/` on
/// every OS, never `\`; None when a part isn't UTF-8, so no file drops out of the hash unnamed.
pub(super) fn git_path(file: &Path, root: &Path) -> Option<String> {
    let root = std::fs::canonicalize(root).ok()?; // tree: the project root itself
    let parts = file
        .strip_prefix(&root)
        .ok()?
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<&str>>>()?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Replaces `range` of `out` with spaces, so a placed path neither counts as a mention nor as
/// computing one.
fn blank(out: &mut String, range: std::ops::Range<usize>) {
    let spaces = " ".repeat(out[range.clone()].chars().count());
    out.replace_range(range, &spaces);
}

#[cfg(test)]
#[path = "reach_tests.rs"]
mod tests;
