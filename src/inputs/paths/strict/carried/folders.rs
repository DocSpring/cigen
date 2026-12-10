//! The folders a write fills (#621): after `curl -o "$RUNNER_TEMP/dl/x.sh"`, a script given
//! `"$RUNNER_TEMP/dl"` may run what's in it. Each folder between a temporary root and the file is
//! noted as a path from that root (`runner_temp/dl`, `/tmp/dl`), so a later word naming it,
//! anything under it, or the root itself (a script may walk into `dl/`) counts as naming what was
//! written. A download into the project notes its folders too (`curl -o dl/x.sh`, #635's second
//! review), as every run of names ending where the file's folder does (`dl`, `a/b`, `b`), and the
//! project's root: a later word ending in one (`dl`, `./dl/`, `"$GITHUB_WORKSPACE/dl"`), or naming
//! the root (`.`, `"$GITHUB_WORKSPACE"`), counts.
//!
//! Both sides are compared as [`plain`] reads them: `//` collapsed, `.` parts dropped, ASCII case
//! ignored and `/private/tmp` read as `/tmp` (a macOS runner's file system ignores case, and
//! `/tmp` is a link there), and `${{ runner.temp }}` or `${{ github.workspace }}` read as the
//! variable. A short option's or `@` file's value is read from where a root starts in it
//! (`-I/tmp/dl`, `@/tmp/dl/args`), as `carried::path_text` reads one. A `..` under a root a folder
//! was noted in counts, wherever it leads: it may climb back in, or follow a link.

use regex::Regex;
use std::sync::LazyLock;

/// Temporary roots a step downloads into, as [`plain`] spells them.
const ROOTS: &[&str] = &["runner_temp/", "/tmp/"];

/// The project's root, as [`plain`] spells `$GITHUB_WORKSPACE`; a relative path starts there.
const WORKSPACE: &str = "github_workspace/";

/// The expressions that name a root in a local action's `run:`.
static EXPRESSIONS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\$\{\{\s*(runner\.temp|env\.runner_temp|github\.workspace|env\.github_workspace)\s*\}\}")
        .expect("a valid regex")
});

/// `text` with each expression naming a root written as its variable, and the workspace as the
/// grammar marks it (`crate::inputs::paths::ROOT`) as `$GITHUB_WORKSPACE`.
fn spelled(text: &str) -> String {
    let text = EXPRESSIONS.replace_all(text, |found: &regex::Captures| {
        match found[1].to_ascii_lowercase().contains("temp") {
            true => "$RUNNER_TEMP",
            false => "$GITHUB_WORKSPACE",
        }
    });
    text.replace(crate::inputs::paths::ROOT, "$GITHUB_WORKSPACE")
}

/// `text` as a path is compared: quotes, `$`, `{` and `}` taken out, ASCII lowercase, `//`
/// collapsed, `.` parts dropped and `/private/tmp` read as `/tmp`. A `..` stays.
pub(super) fn plain(text: &str) -> String {
    let text: String = (spelled(text).chars())
        .filter(|c| !matches!(c, '$' | '{' | '}' | '"' | '\''))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let mut parts: Vec<&str> = (text.split('/'))
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if text.starts_with('/') && parts.starts_with(&["private", "tmp"]) {
        parts.remove(0);
    }
    let mut path = parts.join("/");
    if text.starts_with('/') {
        path.insert(0, '/');
    }
    if text.ends_with('/') && !parts.is_empty() {
        path.push('/');
    }
    path
}

/// The root `text` is under (one of [`ROOTS`] or [`WORKSPACE`]) and its parts below it, if any. A
/// relative path is under the workspace; one that starts at another `/`, `~` or `$` is under none.
fn placed(text: &str) -> Option<(&'static str, Vec<String>)> {
    let path = plain(text);
    let parts = |rest: &str| -> Vec<String> {
        (rest.split('/'))
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect()
    };
    for root in ROOTS.iter().chain([&WORKSPACE]) {
        if let Some(rest) = format!("{path}/").strip_prefix(root) {
            return Some((*root, parts(rest)));
        }
    }
    let raw = spelled(text);
    let raw = raw.trim_matches(['"', '\'']);
    (!raw.starts_with(['/', '~', '$'])).then(|| (WORKSPACE, parts(&path)))
}

/// The folders under a temporary root that a file at `path` sits in (`$RUNNER_TEMP/a/b/x.sh`
/// gives `runner_temp/a` and `runner_temp/a/b`), each as a path from the root.
pub(in crate::inputs) fn folders(path: &str) -> Vec<String> {
    match placed(path) {
        Some((root, parts)) if root != WORKSPACE && !parts.contains(&"..".to_string()) => (1
            ..parts.len())
            .map(|end| format!("{root}{}", parts[..end].join("/")))
            .collect(),
        _ => Vec::new(),
    }
}

/// [`folders`] for a download, which notes the project's folders too: the root, as
/// [`WORKSPACE`], and every run of names ending where the file's folder does, from it
/// (`a/b/x.sh` gives `a/b` and `b`), since it may have been written from a directory a `cd` or a
/// `working-directory` chose.
pub(in crate::inputs) fn download_folders(path: &str) -> Vec<String> {
    match placed(path) {
        Some((WORKSPACE, parts)) if !parts.contains(&"..".to_string()) => {
            let folder = &parts[..parts.len().saturating_sub(1)];
            std::iter::once(WORKSPACE.to_string())
                .chain(
                    (0..folder.len())
                        .map(|start| format!("{WORKSPACE}{}", folder[start..].join("/"))),
                )
                .collect()
        }
        _ => folders(path),
    }
}

/// Whether `text` names one of `folders`, a path under one under a temporary root, the root one
/// sits under, or a path with a `..` there.
pub(in crate::inputs) fn names_folder(folders: &[String], text: &str) -> bool {
    if folders.is_empty() {
        return false;
    }
    let text = spelled(text);
    let raw = text.split(|c: char| c.is_whitespace() || ";&|<>()=:,`\"'".contains(c));
    raw.filter(|word| !word.is_empty())
        .flat_map(candidates)
        .any(|candidate| names(folders, &candidate))
}

/// Whether the word `candidate` names one of `folders` ([`names_folder`]).
fn names(folders: &[String], candidate: &str) -> bool {
    let Some((root, parts)) = placed(candidate) else {
        return false;
    };
    let noted: Vec<&str> = (folders.iter())
        .filter_map(|folder| folder.strip_prefix(root))
        .collect();
    if noted.is_empty() {
        return false;
    }
    if parts.iter().any(|part| part == "..") {
        return true;
    }
    let path = parts.join("/");
    if root == WORKSPACE {
        // Only the folder itself, from wherever it was named: a path under it is a file the
        // project holds or the written file's own name, which `names_written` matches.
        let root_itself = matches!(candidate.trim_matches(['"', '\'']), "." | "./")
            || (parts.is_empty() && plain(candidate).starts_with("github_workspace"));
        return root_itself
            || noted.iter().any(|folder| {
                !folder.is_empty() && (path == *folder || path.ends_with(&format!("/{folder}")))
            });
    }
    path.is_empty()
        || noted.iter().any(|folder| {
            path == *folder
                || path
                    .strip_prefix(*folder)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
}

/// The paths a word may name: itself, and for a short option or an `@` file (`-I/tmp/dl`,
/// `-d$RUNNER_TEMP/dl`, `@/tmp/dl/args`), its text from where a root starts.
fn candidates(word: &str) -> Vec<String> {
    let mut found = vec![word.to_string()];
    let attached = (word.starts_with('-') && !word.starts_with("--")) || word.starts_with('@');
    if attached {
        let starts = ["$RUNNER_TEMP", "${RUNNER_TEMP}", "RUNNER_TEMP", "/"];
        if let Some(at) = starts.iter().filter_map(|start| word.find(start)).min() {
            found.push(word[at..].to_string());
        }
    }
    found
}
