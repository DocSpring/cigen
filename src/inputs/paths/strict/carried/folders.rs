//! The folders a write outside the project fills (#621): after `curl -o "$RUNNER_TEMP/dl/x.sh"`, a
//! script given `"$RUNNER_TEMP/dl"` may run what's in it. Each folder between a temporary root and
//! the file is noted as a path from that root (`RUNNER_TEMP/dl`, `/tmp/dl`), so a later word
//! naming it, or anything under it, counts as naming what was written; the root itself doesn't.

/// Temporary roots a step downloads into, as their text reads with `$`, `{` and `}` taken out.
const ROOTS: &[&str] = &["RUNNER_TEMP/", "/tmp/"];

/// `text` as a path is compared: quotes, `$`, `{` and `}` taken out.
pub(super) fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '$' | '{' | '}' | '"' | '\''))
        .collect()
}

/// The folders under a temporary root that a file at `path` sits in (`$RUNNER_TEMP/a/b/x.sh`
/// gives `RUNNER_TEMP/a` and `RUNNER_TEMP/a/b`), each as a path from the root.
pub(in crate::inputs::paths::strict) fn folders(path: &str) -> Vec<String> {
    let plain = plain(path);
    let Some((root, rest)) = ROOTS
        .iter()
        .find_map(|root| plain.strip_prefix(root).map(|rest| (*root, rest)))
    else {
        return Vec::new();
    };
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    if parts.iter().any(|part| matches!(*part, "." | "..")) {
        return Vec::new();
    }
    (1..parts.len())
        .map(|end| format!("{root}{}", parts[..end].join("/")))
        .collect()
}

/// Whether `text` names one of `folders`, or a path under one.
pub(in crate::inputs::paths::strict) fn names_folder(folders: &[String], text: &str) -> bool {
    let plain = plain(text);
    folders.iter().any(|folder| {
        plain
            .split(|c: char| c.is_whitespace() || ";&|<>()=:,`".contains(c))
            .any(|part| {
                part == folder
                    || part
                        .strip_prefix(folder.as_str())
                        .is_some_and(|rest| rest.starts_with('/'))
            })
    })
}
