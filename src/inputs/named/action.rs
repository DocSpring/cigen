//! What an action's metadata may reach outside its own directory, which cigen doesn't follow:
//! any use of the action path but a literal file under it, and a JavaScript or Docker action
//! whose script or Dockerfile lies outside the directory. Each makes the job unhashable.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::path::{Component, Path};

/// The action path in any spelling: `github.action_path`, `github['action_path']`,
/// `$GITHUB_ACTION_PATH`, or inside a longer expression.
static MENTION: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)action_path").expect("a valid regex"));

/// The plain spellings of the action path, the only ones a literal path may follow.
static PLAIN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)\$\{\{\s*github\.action_path\s*\}\}|\$\{GITHUB_ACTION_PATH\}|\$GITHUB_ACTION_PATH\b",
    )
    .expect("a valid regex")
});

/// What computes a path at run time, anywhere in an action that names its action path: a `..`
/// component (not part of a longer name, `a..b`, `...`, `{1..3}`), a command that walks paths,
/// a `${NAME%…}` or `${NAME#…}` expansion, or an input to the action.
static COMPUTED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?:^|[^\w.])\.\.(?:[^\w.]|$)|\b(?:dirname|realpath|readlink)\b|\$\{[^}]*[%#]|\binputs\s*[.\[]",
    )
    .expect("a valid regex")
});

/// Why the action's metadata may reach outside its directory through its action path. An
/// allowlist over the whole action: every mention of the action path, in any spelling, must be
/// a plain spelling followed by `/` and a literal relative path that ends the word
/// (`sh "${{ github.action_path }}/scripts/run.sh"`), and then nothing anywhere in the action
/// may compute a path (`..`, `dirname`, `realpath`, `readlink`, a `%` or `#` expansion, an
/// input). Anything else is unhashable: the path on its own (`cd "$GITHUB_ACTION_PATH"`, an
/// assignment, a write to `$GITHUB_ENV`), another spelling, or more in the same word. When in
/// doubt, the job runs.
pub(super) fn escapes(metadata: &Value) -> Option<&'static str> {
    let text = text(metadata);
    if !MENTION.is_match(&text) {
        return None;
    }
    let literal = PLAIN
        .find_iter(&text)
        .filter(|found| literal_file(&text, found.start(), found.end()))
        .count();
    (COMPUTED.is_match(&text) || literal != MENTION.find_iter(&text).count())
        .then_some("uses its action path other than as a literal file under it")
}

/// Whether the plain action path at `start..end` of `text` starts a word (alone, or after an
/// opening quote), and is followed by `/`, a literal relative path, and the word's end (the
/// same quote, then whitespace, the end, or `;`, `&`, `|`, `)`).
fn literal_file(text: &str, start: usize, end: usize) -> bool {
    let before = &text[..start];
    let (quote, before) = match before.chars().last() {
        Some(quote @ ('"' | '\'')) => (Some(quote), &before[..before.len() - 1]),
        _ => (None, before),
    };
    if !before.chars().last().is_none_or(char::is_whitespace) {
        return false;
    }
    let Some(rest) = text[end..].strip_prefix('/') else {
        return false;
    };
    let length = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || "._-/".contains(c)))
        .unwrap_or(rest.len());
    if length == 0 {
        return false;
    }
    let mut after = rest[length..].chars();
    if let Some(quote) = quote
        && after.next() != Some(quote)
    {
        return false;
    }
    after
        .next()
        .is_none_or(|c| c.is_whitespace() || ";&|)".contains(c))
}

/// Every key and string in `value`, one to a line.
fn text(value: &Value) -> String {
    let mut out = String::new();
    collect(value, &mut out);
    out
}

fn collect(value: &Value, out: &mut String) {
    match value {
        Value::String(text) => {
            out.push_str(text);
            out.push('\n');
        }
        Value::Array(items) => items.iter().for_each(|item| collect(item, out)),
        Value::Object(map) => {
            for (key, item) in map {
                out.push_str(key);
                out.push('\n');
                collect(item, out);
            }
        }
        _ => {}
    }
}

/// Why a JavaScript or Docker action's `runs` reaches outside its directory: the runner joins
/// `main`, `pre`, `post` and a Dockerfile `image` to the action directory without bounding them,
/// and builds a Dockerfile with its own directory as the context.
pub(super) fn runs_outside(runs: &Value) -> Option<&'static str> {
    let Value::Object(runs) = runs else {
        return None;
    };
    for key in ["main", "pre", "post", "image"] {
        let Some(path) = runs.get(key) else {
            continue;
        };
        let Some(path) = path.as_str() else {
            return Some("has a `runs` path that isn't text");
        };
        if key == "image" && path.starts_with("docker://") {
            continue;
        }
        if !inside(path) {
            return Some("runs a file outside its directory");
        }
    }
    None
}

/// Whether `path`, joined to a directory, stays inside it.
fn inside(path: &str) -> bool {
    let mut depth = 0usize;
    for component in Path::new(&path.replace('\\', "/")).components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return false,
        }
    }
    depth > 0
}

#[cfg(test)]
mod tests;
