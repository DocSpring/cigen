//! What a local action's metadata reaches through its action path. The runner sets the action
//! path to the action's own directory, so a plain spelling of it is placed there: followed by a
//! literal path (`sh "$GITHUB_ACTION_PATH/../shared/s.sh"`), it names that file; as the whole
//! target of a `cd`, it moves the rest of that text there (`cd "$GITHUB_ACTION_PATH" && sh
//! run.sh`). A path that leaves the project, or a mention placed neither way, makes the action
//! unhashable.

use super::{MENTION, PATH_COMPUTED, PLAIN, literal_file, position};
use std::path::{Path, PathBuf};

/// Commands after which a `cd` to the action directory no longer says where the text is.
const MOVES: &[&str] = &["cd", "pushd", "popd"];

/// The files outside `dir` that `strings` (the metadata's text) reach through the action path,
/// as absolute paths, or None when a mention can't be placed inside `root`. Before any is
/// placed, nothing else in the text may compute a path (`..` outside a placed path, `dirname`,
/// a `%` or `#` expansion), so the placed spans are blanked and the rest is checked.
pub(super) fn reached(strings: &[String], dir: &Path, root: &Path) -> Option<Vec<PathBuf>> {
    if !strings.iter().any(|text| MENTION.is_match(text)) {
        return Some(Vec::new());
    }
    let root = std::fs::canonicalize(root).ok()?;
    let dir = &std::fs::canonicalize(dir).ok()?;
    let mut files = Vec::new();
    let mut rest = String::new();
    for text in strings {
        rest.push_str(&place(text, dir, &root, &mut files)?);
        rest.push('\n');
    }
    // Any mention left is one placed neither way (another spelling, more in the same word).
    (!MENTION.is_match(&rest) && !PATH_COMPUTED.is_match(&rest)).then_some(files)
}

/// `text` with each placed mention (and the path or words it places) blanked, pushing the
/// files outside `dir` it reaches; None when a mention after `/` or `cd` leaves `root`.
fn place(text: &str, dir: &Path, root: &Path, files: &mut Vec<PathBuf>) -> Option<String> {
    let mut out = text.to_string();
    for found in PLAIN.find_iter(text) {
        let (start, end) = (found.start(), found.end());
        if let Some(path) = literal_file(text, start, end) {
            let target = inside(&dir.join(path), root)?;
            if !target.is_file() || !position::run_as_shell(text, start, path, dir) {
                continue;
            }
            if !target.starts_with(dir) {
                files.push(target);
            }
            blank(&mut out, start..end + 1 + path.len());
        } else if let Some(after) = cd_target(text, start, end) {
            blank(&mut out, start..end);
            moved(text, after, dir, root, files, &mut out)?;
        }
    }
    Some(out)
}

/// Where the text after a `cd` whose whole target is the plain action path at `start..end`
/// continues, if it is one: `cd` alone at the start of a command, the mention as the whole word
/// (quoted or not), then the end of the command.
fn cd_target(text: &str, start: usize, end: usize) -> Option<usize> {
    let before = &text[..start];
    let (quote, before) = match before.chars().last() {
        Some(quote @ ('"' | '\'')) => (Some(quote), &before[..before.len() - 1]),
        _ => (None, before),
    };
    let command_start = before
        .rfind(|c: char| "\n;|&(`{".contains(c))
        .map_or(0, |at| at + 1);
    let words: Vec<&str> = before[command_start..].split_whitespace().collect();
    if words != ["cd"] || !before.ends_with(char::is_whitespace) {
        return None;
    }
    let mut after = end;
    if let Some(quote) = quote {
        after += text[after..]
            .strip_prefix(quote)
            .map(|_| quote.len_utf8())?;
    }
    let tail = text[after..].trim_start_matches([' ', '\t']);
    (tail.is_empty() || tail.starts_with(['\n', ';', '&'])).then_some(after)
}

/// Reads the text after a `cd` to `dir` (from `after`): no other move may follow, and each word
/// that is a relative path (not starting with `$`, `/` or `~`) is placed from `dir`: one that
/// leaves `root` makes it None, a file outside `dir` is reached, and a word with `..` that stays
/// inside is blanked in `out`.
fn moved(
    text: &str,
    after: usize,
    dir: &Path,
    root: &Path,
    files: &mut Vec<PathBuf>,
    out: &mut String,
) -> Option<()> {
    let mut at = after;
    for word in text[after..].split(|c: char| c.is_whitespace() || ";&|()<>`".contains(c)) {
        let start = at;
        at += word.len() + 1;
        let bare = word.trim_matches(['"', '\'']);
        if MOVES.contains(&bare) {
            return None;
        }
        let literal = !bare.is_empty()
            && bare
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c));
        if !literal || bare.starts_with('/') {
            continue;
        }
        let target = inside(&dir.join(bare), root)?;
        if target.is_file() && !target.starts_with(dir) {
            files.push(target);
        }
        if bare.split('/').any(|part| part == "..") {
            blank(out, start..start + word.len());
        }
    }
    Some(())
}

/// `path` as the kernel reaches it (links followed, `..` from where they lead), if it's inside
/// `root`; a path that doesn't exist resolves as far as it does. None when it leaves `root`.
fn inside(path: &Path, root: &Path) -> Option<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut missing = Vec::new();
    let resolved = loop {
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

/// Replaces `range` of `out` with spaces, so a placed path neither counts as a mention nor as
/// computing one.
fn blank(out: &mut String, range: std::ops::Range<usize>) {
    let end = range.end.min(out.len());
    out.replace_range(range.start..end, &" ".repeat(end - range.start));
}

#[cfg(test)]
#[path = "reach_tests.rs"]
mod tests;
