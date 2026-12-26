//! Paths outside the project a cache or an artifact restored (`steps::restored`): a temporary
//! directory, the home directory or anywhere else (`/opt/d`, STATUS 58). Any word of a later
//! command naming one, however it's spelled (`//tmp/d/x`, `/var/../tmp/d/x`, `-C/tmp/d`,
//! `--file=/tmp/d/x`, `$RUNNER_TEMP`'s real path, `/home/runner/d` for `~/d`), makes the job always
//! run: what's there came from files cigen can't name, so their edits must move the hash, and
//! can't.

use super::Parser;
use super::lex::{Redirect, Word};

/// Where each GitHub-hosted runner keeps `$RUNNER_TEMP` (#916): Linux, macOS, a job's container
/// (where the runner mounts its work directory) and Windows after its drive letter
/// ([`WINDOWS_TEMP`]).
const RUNNER_TEMPS: [&str; 3] = [
    "/home/runner/work/_temp",
    "/Users/runner/work/_temp",
    "/__w/_temp",
];

/// Windows runners' `$RUNNER_TEMP` after the drive letter, which is `D` on most images and `C`
/// on some, so any letter counts (`D:\a\_temp`, `C:/a/_temp`).
const WINDOWS_TEMP: &str = ":/a/_temp";

/// `text` as a path with its spellings evened out: quotes dropped, `${{ runner.temp }}`, `${RUNNER_TEMP}` and
/// each runner's temp directory ([`RUNNER_TEMPS`]) read as `$RUNNER_TEMP`, `${TMPDIR}` as `$TMPDIR`,
/// a Windows path's backslashes as slashes, and empty, `.` and `..` components resolved.
pub(super) fn normalized(text: &str) -> String {
    let text = text.trim().replace(['"', '\''], "");
    let mut text = match drive(&text) {
        // `d:\a\_temp` is `D:/a/_temp`.
        Some(letter) => format!(
            "{}{}",
            letter.to_ascii_uppercase(),
            text[1..].replace('\\', "/")
        ),
        None => text,
    }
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
    let windows = (drive(&path).is_some()).then(|| &path[1..]);
    let found = (RUNNER_TEMPS.iter())
        .find_map(|temp| path.strip_prefix(temp))
        .or_else(|| windows.and_then(|path| path.strip_prefix(WINDOWS_TEMP)));
    match found {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("$RUNNER_TEMP{rest}"),
        _ => home(path),
    }
}

/// The home directory of each GitHub-hosted runner, and of a job's container: a path under one
/// reads from `~`, as a restore into `~/.cache/d` and a word naming `/home/runner/.cache/d/x` are
/// the same place. The workspace and the runner's temporary directory under
/// `/home/runner/work` stay as they are.
const HOMES: &[&str] = &["/home/runner", "/Users/runner", "/github/home"];

/// `path` from `~` when it's under one of the [`HOMES`].
fn home(path: String) -> String {
    if under(&path, "/home/runner/work") {
        return path;
    }
    let found = HOMES.iter().find_map(|home| {
        path.strip_prefix(home)
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    });
    match found {
        Some(rest) => format!("~{rest}"),
        None => path,
    }
}

/// The drive letter of a Windows path that starts with one (`D:\a`, `D:/a`).
fn drive(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic)?;
    (chars.next() == Some(':') && matches!(chars.next(), Some('/' | '\\'))).then_some(letter)
}

/// What a line of a restore's `path:` (or a CircleCI `attach_workspace`'s `at:`) fills.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs) enum Restore {
    /// A directory outside the project, as [`normalized`] spells it: the path up to its first
    /// component with a glob (`/tmp/d/*.log` fills `/tmp/d`, `~/.cache/tools` itself).
    Outside(String),
    /// Nothing outside the project: an exclusion (`!…`), an empty line, or a path in the
    /// workspace, which a cache's key is the user's to build from what the job reads.
    Inside,
    /// A place cigen can't name: a variable other than `$RUNNER_TEMP` and `$TMPDIR`,
    /// an expression other than `runner.temp` and `github.workspace`, or a glob with no folder
    /// before it (`/**/bin`). It may be anywhere (STATUS 58).
    Unknown,
}

/// What `line`, a line of a restore's `path:`, fills ([`Restore`]).
pub(in crate::inputs) fn restored_prefix(line: &str) -> Restore {
    let line = line.trim();
    if line.is_empty() || line.starts_with('!') {
        return Restore::Inside;
    }
    let path = normalized(&from_workspace(line));
    let plain: Vec<&str> = path
        .split('/')
        .take_while(|part| !part.contains(['*', '?', '[', '{']))
        .collect();
    let prefix = plain.join("/");
    if under(&prefix, WORKSPACE) {
        return Restore::Inside;
    }
    let root = ["$RUNNER_TEMP", "$TMPDIR"]
        .iter()
        .find_map(|root| prefix.strip_prefix(root))
        .unwrap_or(&prefix);
    let named = !root.contains('$') && !matches!(prefix.as_str(), "" | "/");
    // A path from a drive (`D:/a`) or `~` is as good as one from the root.
    if named && (prefix.starts_with(['/', '$', '~']) || drive(&prefix).is_some()) {
        Restore::Outside(prefix)
    } else {
        Restore::Unknown
    }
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
    for variable in ["$GITHUB_WORKSPACE", "${GITHUB_WORKSPACE}"] {
        if let Some(rest) = unquoted.strip_prefix(variable)
            && (rest.is_empty() || rest.starts_with('/'))
        {
            return format!("{WORKSPACE}{rest}");
        }
    }
    if unquoted.starts_with(['/', '$', '~']) || drive(unquoted).is_some() {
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
    let relative = !value.starts_with(['/', '~']) && drive(value).is_none();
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
