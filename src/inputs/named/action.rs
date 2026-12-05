//! What an action's metadata may reach outside its own directory, which cigen doesn't follow:
//! a path built from the action path in any way but a literal one, and a JavaScript or Docker
//! action whose script or Dockerfile lies outside the directory. Each makes the job unhashable.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::path::{Component, Path};

/// The action path in any spelling: `github.action_path`, `github['action_path']`,
/// `$GITHUB_ACTION_PATH`, or inside a longer expression.
static MENTION: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)action_path").expect("a valid regex"));

/// The plain spellings of the action path, which a literal path may follow.
static PLAIN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)\$\{\{\s*github\.action_path\s*\}\}|\$\{GITHUB_ACTION_PATH\}|\$GITHUB_ACTION_PATH\b",
    )
    .expect("a valid regex")
});

/// What computes a path at run time: a `..` component (not part of a longer name, `a..b`,
/// `...`, `{1..3}`), a command that walks paths, a `${NAME%…}` or `${NAME#…}` expansion, or an
/// input to the action.
static COMPUTED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i)(?:^|[^\w.])\.\.(?:[^\w.]|$)|\b(?:dirname|realpath|readlink)\b|\$\{[^}]*[%#]|\binputs\s*[.\[]",
    )
    .expect("a valid regex")
});

/// A placeholder for a plain action path: no character a step's text can hold.
const HERE: char = '\u{0}';

/// Why the action's metadata may reach outside its directory through its action path. Each
/// step is read on its own, and everything outside the steps as one more: when it names the
/// action path, the only path it may build from it is the plain spelling followed by literal
/// text. A `..`, `dirname`, `realpath`, `readlink`, a `%` or `#` expansion or an input anywhere
/// in it, another spelling of the action path, or a variable or expression in the same word
/// makes it unhashable: when in doubt, the job runs.
pub(super) fn escapes(metadata: &Value) -> Option<&'static str> {
    let mut rest = metadata.clone();
    let steps = rest
        .get_mut("runs")
        .and_then(|runs| runs.as_object_mut())
        .and_then(|runs| runs.remove("steps"));
    let mut parts = vec![rest];
    if let Some(Value::Array(steps)) = steps {
        parts.extend(steps);
    }
    parts
        .iter()
        .any(|part| builds_a_path(&text(part)))
        .then_some("builds a path from its action path that cigen can't follow")
}

/// Whether `text` builds a path from the action path at run time.
fn builds_a_path(text: &str) -> bool {
    if !MENTION.is_match(text) {
        return false;
    }
    if COMPUTED.is_match(text) {
        return true;
    }
    let plain = PLAIN.replace_all(text, HERE.to_string().as_str());
    if MENTION.is_match(&plain) {
        return true;
    }
    plain
        .split(char::is_whitespace)
        .filter(|word| word.contains(HERE))
        .any(|word| word.replace(HERE, "").contains(['$', '`']))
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
