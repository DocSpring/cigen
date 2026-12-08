//! What a local action's metadata reaches through its action path. The runner sets the action
//! path to the action's own directory, so a plain spelling of it is placed there, in two forms
//! only. Followed by a literal path that a shell runs (`sh "$GITHUB_ACTION_PATH/../shared/s.sh"`),
//! it names that file. As the whole target of a `cd` that is a step's first command
//! (`cd "$GITHUB_ACTION_PATH" && sh run.sh`), it moves the rest of that step's text there, which
//! may then hold only literal words: no expansion, no `pwd`, no other change of directory. A path
//! that leaves the project, a `..` to anything but a file a shell runs, or a mention placed
//! neither way makes the action unhashable.

use super::{MENTION, PATH_COMPUTED, PLAIN, literal_file, position};
use once_cell::sync::Lazy;
use regex::Regex;
use std::path::{Component, Path, PathBuf};

/// Commands that change or print the directory, which may not follow a placed `cd`.
const MOVES: &[&str] = &["cd", "pushd", "popd", "pwd", "dirs"];

/// Shell expansions that compute a path from a variable, beyond `PATH_COMPUTED`'s: `${X/a/b}`,
/// `${X:offset}` (not `${X:-default}` and its kin) and `${!X}`.
pub(super) static EXPANSION_COMPUTED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\$\{[A-Za-z_][A-Za-z0-9_]*(?:/|:[^-=?+}])|\$\{!").expect("a valid regex")
});

/// What the metadata reaches through its action path.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Reach {
    /// The files outside the action's directory, as absolute paths inside the project.
    pub(super) files: Vec<PathBuf>,
    /// Whether a step changes into the action's directory, so its files run there.
    pub(super) moved: bool,
}

/// What `runs` (the steps' `run:` texts) and `others` (every other key and string of the
/// metadata) reach through the action path, or None when a mention can't be placed inside
/// `root`. A file outside the action directory `dir` is reached only from a `run:` text. Placed
/// spans are blanked, and nothing in the rest may mention the action path or compute a path.
pub(super) fn reached(
    runs: &[String],
    others: &[String],
    dir: &Path,
    root: &Path,
) -> Option<Reach> {
    if !runs.iter().chain(others).any(|text| MENTION.is_match(text)) {
        return Some(Reach::default());
    }
    let root = std::fs::canonicalize(root).ok()?;
    let dir = &std::fs::canonicalize(dir).ok()?;
    let mut reach = Reach::default();
    let mut rest = String::new();
    for (text, run) in runs
        .iter()
        .map(|text| (text, true))
        .chain(others.iter().map(|text| (text, false)))
    {
        rest.push_str(&place(text, run, dir, &root, &mut reach)?);
        rest.push('\n');
    }
    // Any mention left is one placed neither way (another spelling, more in the same word).
    let computed = PATH_COMPUTED.is_match(&rest) || EXPANSION_COMPUTED.is_match(&rest);
    (!MENTION.is_match(&rest) && !computed).then_some(reach)
}

/// `text` with each placed mention (and the path or text it places) blanked, adding what it
/// reaches to `reach`; None when a placed path leaves `root`, or a placed `cd` is followed by
/// anything but literal words.
fn place(text: &str, run: bool, dir: &Path, root: &Path, reach: &mut Reach) -> Option<String> {
    let mut out = text.to_string();
    if run && let Some((start, after)) = leading_cd(text) {
        moved(&text[after..], dir, root, &mut reach.files)?;
        reach.moved = true;
        blank(&mut out, start..text.len());
        return Some(out);
    }
    for found in PLAIN.find_iter(text) {
        let (start, end) = (found.start(), found.end());
        let Some(path) = literal_file(text, start, end) else {
            continue;
        };
        let target = inside(&dir.join(path), root)?;
        if !target.is_file() || !position::run_as_shell(text, start, path, dir) {
            continue;
        }
        if !target.starts_with(dir) {
            // Only a step's own text runs a file; elsewhere (`env:`, `with:`) it stays a mention.
            if !run {
                continue;
            }
            reach.files.push(target);
        }
        blank(&mut out, start..end + 1 + path.len());
    }
    Some(out)
}

/// Where the text after a leading `cd` to the plain action path continues, and where the `cd`
/// starts: `cd` as the text's first word, the mention as its whole target (quoted or not), then
/// the end, a newline, `;` or `&&`. A `cd` anywhere else (after another command, inside `$( )`,
/// in a branch that may not run) isn't placed.
fn leading_cd(text: &str) -> Option<(usize, usize)> {
    let start = text.len() - text.trim_start().len();
    let after_cd = text[start..].strip_prefix("cd")?;
    let target = after_cd.trim_start_matches([' ', '\t']);
    if target.len() == after_cd.len() {
        return None;
    }
    let at = text.len() - target.len();
    let (quote, at) = match target.chars().next() {
        Some(quote @ ('"' | '\'')) => (Some(quote), at + 1),
        _ => (None, at),
    };
    let found = PLAIN
        .find_at(text, at)
        .filter(|found| found.start() == at)?;
    let mut after = found.end();
    if let Some(quote) = quote {
        after += text[after..]
            .strip_prefix(quote)
            .map(|_| quote.len_utf8())?;
    }
    let tail = text[after..].trim_start_matches([' ', '\t']);
    let ends = tail.is_empty()
        || tail.starts_with(['\n', ';'])
        || (tail.starts_with("&&") && !tail.starts_with("&&&"));
    ends.then_some((start, after))
}

/// Reads the text after a placed `cd` to `dir`. It may hold only literal words (ASCII letters,
/// digits and `._-/=:,+@%`, each whole word optionally in one pair of quotes) between spaces,
/// newlines, `;`, `&` and `|`: no expansion of any kind, so nothing can carry the directory on
/// or build a path from it, and no command that moves or prints it. A word that is a relative
/// path reaching outside `dir` must be a file a shell runs, and is reached; any other `..`, or a
/// path that leaves `root`, makes it None.
fn moved(rest: &str, dir: &Path, root: &Path, files: &mut Vec<PathBuf>) -> Option<()> {
    let literal = |c: char| c.is_ascii_alphanumeric() || "._-/=:,+@%".contains(c);
    if !rest
        .chars()
        .all(|c| literal(c) || " \t\n;&|\"'".contains(c))
    {
        return None;
    }
    for command in rest.split(['\n', ';', '&', '|']) {
        let words = command
            .split([' ', '\t'])
            .filter(|word| !word.is_empty())
            .map(unquote)
            .collect::<Option<Vec<&str>>>()?;
        for (at, word) in words.iter().enumerate() {
            if MOVES.contains(word) {
                return None;
            }
            let climbs = word.split(['/', '=', ':', ',']).any(|part| part == "..");
            if word.starts_with('/') {
                continue;
            }
            let target = inside(&dir.join(word), root)?;
            if !climbs && (target.starts_with(dir) || !target.exists()) {
                continue;
            }
            // Outside the directory: only a file a shell runs, as the command or after one runner.
            let runner = match &words[..at] {
                [] => target.is_file() && position::shell_script(&target),
                [runner] => matches!(*runner, "sh" | "bash" | "source" | "."),
                _ => false,
            };
            if !target.is_file() || !runner {
                return None;
            }
            if !target.starts_with(dir) {
                files.push(target);
            }
        }
    }
    Some(())
}

/// `word` without one pair of quotes around it; None when a quote stands anywhere else.
fn unquote(word: &str) -> Option<&str> {
    for quote in ['"', '\''] {
        if let Some(inner) = word
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return (!inner.contains(['"', '\''])).then_some(inner);
        }
    }
    (!word.contains(['"', '\''])).then_some(word)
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

/// `file` (absolute, inside `root`) as git names it from `root`: its parts joined by `/` on
/// every OS, never `\`; None when a part isn't UTF-8, so no file drops out of the hash unnamed.
pub(super) fn git_path(file: &Path, root: &Path) -> Option<String> {
    let root = std::fs::canonicalize(root).ok()?;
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
