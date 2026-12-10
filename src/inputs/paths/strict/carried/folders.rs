//! The folders a write outside the project fills (#621): after `curl -o "$RUNNER_TEMP/dl/x.sh"`, a
//! script given `"$RUNNER_TEMP/dl"` may run what's in it. Each folder between a temporary root and
//! the file is noted as a path from that root (`RUNNER_TEMP/dl`, `/tmp/dl`), so a later word
//! naming it, anything under it, or the root itself (a script may walk into `dl/`) counts as naming
//! what was written. Both sides are compared normalised: `//` collapsed and `.` parts dropped
//! (`"$RUNNER_TEMP/./dl"`, `//tmp/dl`), and a short option's or `@` file's value read from where
//! a root starts in it (`-I/tmp/dl`, `@/tmp/dl/args`), as `carried::path_text` reads one.

/// Temporary roots a step downloads into, as their text reads with `$`, `{` and `}` taken out.
const ROOTS: &[&str] = &["RUNNER_TEMP/", "/tmp/"];

/// `text` as a path is compared: quotes, `$`, `{` and `}` taken out, `//` collapsed and `.`
/// parts dropped. A `..` stays, so a climb is never taken for a folder under a root.
pub(super) fn plain(text: &str) -> String {
    let text: String = (text.chars())
        .filter(|c| !matches!(c, '$' | '{' | '}' | '"' | '\''))
        .collect();
    let parts: Vec<&str> = (text.split('/'))
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let mut path = parts.join("/");
    if text.starts_with('/') {
        path.insert(0, '/');
    }
    if text.ends_with('/') && !parts.is_empty() {
        path.push('/');
    }
    path
}

/// The folders under a temporary root that a file at `path` sits in (`$RUNNER_TEMP/a/b/x.sh`
/// gives `RUNNER_TEMP/a` and `RUNNER_TEMP/a/b`), each as a path from the root.
pub(in crate::inputs) fn folders(path: &str) -> Vec<String> {
    let plain = plain(path);
    let Some((root, rest)) = ROOTS
        .iter()
        .find_map(|root| plain.strip_prefix(root).map(|rest| (*root, rest)))
    else {
        return Vec::new();
    };
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    if parts.contains(&"..") {
        return Vec::new();
    }
    (1..parts.len())
        .map(|end| format!("{root}{}", parts[..end].join("/")))
        .collect()
}

/// Whether `text` names one of `folders`, a path under one, or the root one sits under.
pub(in crate::inputs) fn names_folder(folders: &[String], text: &str) -> bool {
    if folders.is_empty() {
        return false;
    }
    let raw = text.split(|c: char| c.is_whitespace() || ";&|<>()=:,`\"'".contains(c));
    raw.flat_map(candidates).any(|candidate| {
        let candidate = plain(&candidate);
        let bare = candidate.trim_end_matches('/');
        folders.iter().any(|folder| {
            let root = ROOTS.iter().find(|root| folder.starts_with(*root));
            bare == folder
                || bare
                    .strip_prefix(folder.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
                || root.is_some_and(|root| bare == root.trim_end_matches('/'))
        })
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
