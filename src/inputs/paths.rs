//! Turning the words of a step into project files: which directories a step's paths may start
//! from, and how a path resolves from one of them.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_yaml::Mapping;
use std::borrow::Cow;
use std::path::{Component, Path};

/// Where a directory a step names is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    /// A directory in the project (`""` for the root).
    Inside(String),
    /// Outside the project: an absolute path, the home directory, a runner's temporary
    /// directory, or a path that leaves the project. Project files aren't reached from there.
    Outside,
    /// Somewhere cigen can't tell: an expression, a variable, a command's output.
    Unknown,
}

/// The workspace, written as GitHub's expression or variable or as CircleCI's default working
/// directory (`~/project`): replaced by `.`, so the path after it is a project path.
static WORKSPACE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"\$\{\{\s*github\.workspace\s*\}\}|\$\{GITHUB_WORKSPACE\}|\$GITHUB_WORKSPACE\b|~/project\b")
        .expect("a valid regex")
});

/// Variables that name a directory outside the project.
const OUTSIDE_VARIABLES: &[&str] = &["HOME", "RUNNER_TEMP", "RUNNER_TOOL_CACHE", "TMPDIR"];

/// `text` with the workspace (`${{ github.workspace }}`, `$GITHUB_WORKSPACE`, `~/project`)
/// written as `.`.
pub(super) fn workspace_relative(text: &str) -> Cow<'_, str> {
    WORKSPACE.replace_all(text, ".")
}

/// The words of a step's text: split on whitespace, quotes and shell punctuation, so
/// `FOO=1 ./bin/run --config=ci/a.yml` gives `./bin/run` and `ci/a.yml`.
pub(super) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "'\"`;|&()<>=,{}[]".contains(c))
        .filter(|word| !word.is_empty())
}

/// A word as a path inside the project, or None for absolute paths and paths that leave it.
pub(crate) fn project_path(word: &str) -> Option<String> {
    resolve("", word)
}

/// `word` as a path inside the project when it starts from `dir` (itself a path inside the
/// project, `""` for the root), with `..` resolved. None for an absolute path, one that leaves
/// the project, or one that resolves to the root itself.
pub(super) fn resolve(dir: &str, word: &str) -> Option<String> {
    join(dir, word).filter(|path| !path.is_empty())
}

/// A directory a step names (a `working-directory`, a `cd` target), starting from `base`.
pub(super) fn directory(base: &str, text: &str) -> Place {
    let text = workspace_relative(text.trim());
    let text = text.trim_matches(|c| c == '"' || c == '\'');
    if text.is_empty() || text == "~" || text.starts_with("~/") || text.starts_with('/') {
        return Place::Outside;
    }
    let variable = text
        .strip_prefix("${")
        .and_then(|rest| rest.split_once('}'))
        .map(|(name, rest)| (name, rest))
        .or_else(|| {
            let rest = text.strip_prefix('$')?;
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            Some(rest.split_at(end))
        });
    if let Some((name, rest)) = variable
        && OUTSIDE_VARIABLES.contains(&name)
        && (rest.is_empty() || rest.starts_with('/'))
    {
        return Place::Outside;
    }
    if text.contains('$') || text.contains('`') || text.starts_with('~') {
        return Place::Unknown;
    }
    match join(base, text) {
        Some(dir) => Place::Inside(dir),
        None => Place::Outside,
    }
}

/// `path` from `dir`, both inside the project, `..` resolved; `""` for the root. A Windows
/// path's backslashes count as separators.
fn join(dir: &str, path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for component in Path::new(&path).components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/"))
}

/// What each `cd` and `pushd` in `text` moves to, in order, as written. Flags (`cd -P`) are
/// skipped; a bare `cd` moves home (`~`); `cd -` moves back to a directory already counted, so
/// it adds nothing; `cd "$(git rev-parse --show-toplevel)"` moves to the root (`.`).
pub(super) fn cd_targets(text: &str) -> Vec<&str> {
    let tokens = shell_tokens(text);
    let mut targets = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if !matches!(*token, "cd" | "pushd") {
            continue;
        }
        let mut rest = tokens[index + 1..]
            .iter()
            .copied()
            .skip_while(|token| token.starts_with('-') && *token != "-");
        match rest.next() {
            None | Some(";") => targets.push("~"),
            Some("-") => {}
            Some("$(git") if rest.next() == Some("rev-parse") => {
                if rest.next() == Some("--show-toplevel") {
                    targets.push(".");
                } else {
                    targets.push("$(git");
                }
            }
            Some(target) => targets.push(target),
        }
    }
    targets
}

/// `text` split on whitespace, with `;`, `|`, `&` and newlines as a `;` token of their own and
/// quotes and a subshell's parentheses taken off each word's ends.
fn shell_tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    for piece in text.split_inclusive(|c| ";|&\n".contains(c)) {
        let (word_part, separated) = match piece.char_indices().last() {
            Some((at, c)) if ";|&\n".contains(c) => (&piece[..at], true),
            _ => (piece, false),
        };
        tokens.extend(
            word_part
                .split_whitespace()
                .map(|word| word.trim_matches(|c| "\"'()".contains(c)))
                .filter(|word| !word.is_empty()),
        );
        if separated {
            tokens.push(";");
        }
    }
    tokens
}

/// GitHub's `defaults.run.working-directory` in a `github:` block.
pub(super) fn default_working_directory(block: Option<&Mapping>) -> Option<Place> {
    let value = block?
        .get("defaults")?
        .get("run")?
        .get("working-directory")?;
    Some(match value.as_str() {
        Some(text) => directory("", text),
        None => Place::Unknown,
    })
}

#[cfg(test)]
mod tests;
