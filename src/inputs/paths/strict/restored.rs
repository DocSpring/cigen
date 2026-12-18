//! Paths under a temporary directory a cache or an artifact restored (`steps::restored`). Any
//! word of a later command naming one, however it's spelled (`//tmp/d/x`, `/var/../tmp/d/x`,
//! `-C/tmp/d`, `--file=/tmp/d/x`, `$RUNNER_TEMP`'s real path), makes the job always run: what's
//! there came from files cigen can't name, so their edits must move the hash, and can't.

use super::Parser;
use super::lex::{Redirect, Word};

/// Where a temporary directory starts, as [`normalized`] spells it.
const ROOTS: &[&str] = &[
    "/tmp",
    "/var/tmp",
    "/private/tmp",
    "/dev/shm",
    "$RUNNER_TEMP",
    "$TMPDIR",
];

/// `text` as a path with its spellings evened out: quotes dropped, `${{ runner.temp }}`, `${RUNNER_TEMP}` and
/// the runner's `/home/runner/work/_temp` read as `$RUNNER_TEMP`, `${TMPDIR}` as `$TMPDIR`,
/// and empty, `.` and `..` components resolved.
pub(super) fn normalized(text: &str) -> String {
    let mut text = text
        .trim()
        .replace(['"', '\''], "")
        .replace("${RUNNER_TEMP}", "$RUNNER_TEMP")
        .replace("${TMPDIR}", "$TMPDIR");
    if let Some(start) = text.find("${{")
        && let Some(end) = text[start..].find("}}")
    {
        let inside: String = text[start + 3..start + end]
            .chars()
            .filter(|letter| !letter.is_whitespace())
            .collect();
        if inside == "runner.temp" {
            text.replace_range(start..start + end + 2, "$RUNNER_TEMP");
        }
    }
    let absolute = text.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let joined = parts.join("/");
    let path = if absolute {
        format!("/{joined}")
    } else {
        joined
    };
    match path.strip_prefix("/home/runner/work/_temp") {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("$RUNNER_TEMP{rest}"),
        _ => path,
    }
}

/// The directory a line of a restore's `path:` fills, if it's in a temporary directory: the
/// path up to its first component with a glob (`/tmp/d/*.log` fills `/tmp/d`). `None` for an
/// exclusion (`!…`) or a path elsewhere.
pub(in crate::inputs) fn restored_prefix(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('!') {
        return None;
    }
    let path = normalized(&from_workspace(line));
    let plain: Vec<&str> = path
        .split('/')
        .take_while(|part| !part.contains(['*', '?', '[', '{']))
        .collect();
    let prefix = plain.join("/");
    ROOTS
        .iter()
        .any(|root| under(&prefix, root))
        .then_some(prefix)
}

/// Where a GitHub-hosted runner checks the project out: two levels under the `work` directory
/// that holds `_temp` (`/home/runner/work/<repo>/<repo>`). A restore's relative `path:` and one
/// from `${{ github.workspace }}` start there, so `../../_temp/d` is `$RUNNER_TEMP/d` (#474).
const WORKSPACE: &str = "/home/runner/work/repo/repo";

/// A restore's `path:` line written from the root: `${{ github.workspace }}` (any spacing) as
/// [`WORKSPACE`], and a relative path under it. `~`, a variable and an absolute path stand.
fn from_workspace(line: &str) -> String {
    let unquoted = line.trim_matches(['"', '\'']);
    if let Some(start) = unquoted.find("${{")
        && let Some(end) = unquoted[start..].find("}}")
    {
        let inside: String = (unquoted[start + 3..start + end].chars())
            .filter(|letter| !letter.is_whitespace())
            .collect();
        if start == 0 && inside == "github.workspace" {
            return format!("{WORKSPACE}{}", &unquoted[end + 2..]);
        }
    }
    if unquoted.starts_with(['/', '$', '~']) {
        return line.to_string();
    }
    format!("{WORKSPACE}/{unquoted}")
}

/// Whether `text` (quotes aside; after `=`, its value) has a `..` cigen can't resolve: one that
/// climbs above where a relative path starts (`../x`, `a/../../x`), or one that undoes a
/// variable, an expression or `~` (`$PWD/../x`, `${{ github.workspace }}/../x`, `~/../x`),
/// which may be any number of directories deep.
fn climbs(text: &str) -> bool {
    let text = text.replace(['"', '\''], "");
    let value = text
        .rsplit_once('=')
        .map_or(text.as_str(), |(_, value)| value);
    let relative = !value.starts_with(['/', '~']);
    let mut parts: Vec<&str> = Vec::new();
    for part in value.split('/') {
        match part {
            "" | "." => {}
            ".." => match parts.pop() {
                Some(popped) if popped.contains('$') || popped == "~" => return true,
                Some(_) => {}
                None => {
                    if relative {
                        return true;
                    }
                }
            },
            part => parts.push(part),
        }
    }
    false
}

/// Whether `path` is `prefix` or under it.
fn under(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Parser<'_> {
    /// Whether a word of the command (`words`, `redirects`) names a path under a restored
    /// directory: the word, an option's value after `=`, or its text from a `/` or `$`.
    pub(super) fn names_restored(&self, words: &[Word], redirects: &[Redirect]) -> bool {
        if self.restored.is_empty() {
            return false;
        }
        words
            .iter()
            .chain(redirects.iter().map(|redirect| &redirect.target))
            .any(|word| {
                let text = word.text.as_str();
                let starts = text
                    .char_indices()
                    .filter(|(at, letter)| *at == 0 || matches!(letter, '/' | '$' | '='))
                    .map(|(at, letter)| if letter == '=' { at + 1 } else { at });
                // A `..` cigen can't resolve may land in one: it doesn't know which directory the
                // step is in, nor how deep a variable's directory is (#474).
                climbs(text)
                    || starts.into_iter().any(|at| {
                        let path = normalized(&text[at..]);
                        self.restored.iter().any(|prefix| under(&path, prefix))
                    })
            })
    }
}
