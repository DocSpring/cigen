//! What an action may reach outside its own directory, which cigen doesn't follow: any use of
//! the action path but a literal file under it that a shell runs, in its metadata or any of its
//! files, a path a file computes (`..`, `$0`, `caller`), any action but a composite or Docker
//! one, a Docker entrypoint other than a shell, and a Dockerfile outside the directory. Each
//! makes the job unhashable.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

/// The action path in any spelling: `github.action_path`, `github['action_path']`,
/// `$GITHUB_ACTION_PATH`, or inside a longer expression.
static MENTION: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)action_path").expect("a valid regex"));

/// The plain spellings of the action path, the only ones a literal path may follow. The
/// expression's name is read in any case, as GitHub reads it; the variable only as it's set.
static PLAIN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?i:\$\{\{\s*github\.action_path\s*\}\})|\$\{GITHUB_ACTION_PATH\}|\$GITHUB_ACTION_PATH\b",
    )
    .expect("a valid regex")
});

/// What computes a path at run time, anywhere in an action that names its action path: a `..`
/// component (not part of a longer name, `a..b`, `...`, `{1..3}`), a command that walks paths,
/// or a `${NAME%…}` or `${NAME#…}` expansion.
static PATH_COMPUTED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:^|[^\w.])\.\.(?:[^\w.]|$)|\b(?:dirname|realpath|readlink)\b|\$\{[^}]*[%#]")
        .expect("a valid regex")
});

/// An input to the action, which GitHub pastes into a step's text before the shell reads it, so
/// it may be any code.
static INPUT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\binputs\s*[.\[]").expect("a valid regex"));

/// What finds a file's own place, which a file in the action may build a path from: the shell's
/// `$0` (and `${0…}` in any form), `BASH_SOURCE`, `BASH_ARGV0`, `caller`, `declare -F` (a
/// function's file, under `extdebug` or `bash --debugger`), `/proc/` (`/proc/$$/cmdline`) and
/// `ps` (its own arguments), and Node's `__dirname`, `__filename` and `import.meta` (a shell
/// script may still run them).
/// The shell can find its place in more ways than any list of tokens holds (STATUS, known
/// problem 41).
static OWN_PLACE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"__dirname|__filename|import\.meta|\$0\b|\$\{0|BASH_SOURCE|BASH_ARGV0|\bcaller\b|declare\s+-[A-Za-z]*F|/proc/|\bps\b",
    )
    .expect("a valid regex")
});

/// A POSIX shell script by its first line: `#!/bin/sh`, `#!/usr/bin/env bash` and the like.
static SHELL_SHEBANG: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^#!\s*(?:/usr)?(?:/bin/|/usr/bin/env\s+|/bin/env\s+)(?:sh|bash)(?:\s|$)")
        .expect("a valid regex")
});

/// Why the action's metadata may reach outside its directory through its action path. An
/// allowlist over the whole action: every mention of the action path, in any spelling, must be
/// a plain spelling followed by `/` and a literal relative path that ends the word and names a
/// file in the action `dir` (`sh "${{ github.action_path }}/scripts/run.sh"`), never a
/// directory (`cd`, `working-directory`), and then nothing anywhere in the metadata
/// may compute a path (`..`, `dirname`, `realpath`, `readlink`, a `%` or `#` expansion, an
/// input). Anything else is unhashable: the path on its own (`cd "$GITHUB_ACTION_PATH"`, an
/// assignment, a write to `$GITHUB_ENV`), another spelling, or more in the same word. When in
/// doubt, the job runs.
///
/// The action path is placed in the action's own directory (`reach`): a literal path after it may
/// climb with `..` and a `cd` to it moves the rest of its text there, as long as each stays inside
/// `root`. The files outside `dir` they reach are returned, to be hashed. An input in a step's
/// `env:` only sets a variable, so it counts only elsewhere.
pub(super) fn escapes(
    metadata: &Value,
    dir: &Path,
    root: &Path,
) -> Result<Vec<PathBuf>, &'static str> {
    const WHY: &str = "uses its action path in a way cigen can't place";
    let mut strings = Vec::new();
    collect(metadata, &mut strings);
    let files = reach::reached(&strings, dir, root).ok_or(WHY)?;
    let mentioned = strings.iter().any(|text| MENTION.is_match(text));
    if mentioned && INPUT.is_match(&text(&without_step_env(metadata))) {
        return Err(WHY);
    }
    Ok(files)
}

/// `metadata` without its steps' `env:` mappings.
fn without_step_env(metadata: &Value) -> Value {
    let mut metadata = metadata.clone();
    if let Some(Value::Array(steps)) = metadata.pointer_mut("/runs/steps") {
        for step in steps {
            if let Value::Object(step) = step {
                step.remove("env");
            }
        }
    }
    metadata
}

/// The text of a file of the action that cigen can read for paths, which only a POSIX shell
/// script (`.sh`, or no extension and a `sh` or `bash` shebang) or a `Dockerfile` is, and only
/// as UTF-8. Every other file (Python, JavaScript, Ruby, PowerShell, a binary, UTF-16) may find
/// its own place in ways no list of tokens covers, so it makes the job unhashable: `None`.
pub(super) fn readable(path: &Path, bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8(bytes.to_vec()).ok()?;
    let name = path.file_name()?.to_str()?;
    let shell = match path.extension() {
        Some(extension) => extension == "sh",
        None => name == "Dockerfile" || SHELL_SHEBANG.is_match(&text),
    };
    shell.then_some(text)
}

/// Whether a file of the action may reach outside its directory: the metadata's rule, and
/// anything that computes a path or finds the file's own place, even without the action path.
pub(super) fn file_escapes(text: &str, dir: &Path) -> bool {
    PATH_COMPUTED.is_match(text)
        || INPUT.is_match(text)
        || OWN_PLACE.is_match(text)
        || uses_its_path(text, dir)
}

/// Whether `text` uses the action path other than as a literal file in `dir`.
fn uses_its_path(text: &str, dir: &Path) -> bool {
    if !MENTION.is_match(text) {
        return false;
    }
    let literal = PLAIN
        .find_iter(text)
        .filter_map(|found| {
            Some((
                found.start(),
                literal_file(text, found.start(), found.end())?,
            ))
        })
        .filter(|&(at, path)| {
            inside(path) && dir.join(path).is_file() && position::run_as_shell(text, at, path, dir)
        })
        .count();
    literal != MENTION.find_iter(text).count()
}

/// Whether the plain action path at `start..end` of `text` starts a word (alone, or after an
/// opening quote), and is followed by `/`, a literal relative path, and the word's end (the
/// same quote, then whitespace, the end, or `;`, `&`, `|`, `)`): the path, if so.
fn literal_file(text: &str, start: usize, end: usize) -> Option<&str> {
    let before = &text[..start];
    let (quote, before) = match before.chars().last() {
        Some(quote @ ('"' | '\'')) => (Some(quote), &before[..before.len() - 1]),
        _ => (None, before),
    };
    if !before.chars().last().is_none_or(char::is_whitespace) {
        return None;
    }
    let rest = text[end..].strip_prefix('/')?;
    let length = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || "._-/".contains(c)))
        .unwrap_or(rest.len());
    if length == 0 {
        return None;
    }
    let mut after = rest[length..].chars();
    if let Some(quote) = quote
        && after.next() != Some(quote)
    {
        return None;
    }
    after
        .next()
        .is_none_or(|c| c.is_whitespace() || ";&|)".contains(c))
        .then_some(&rest[..length])
}

/// Every key and string in `value`, one to a line.
fn text(value: &Value) -> String {
    let mut strings = Vec::new();
    collect(value, &mut strings);
    strings.join("\n")
}

/// Every key and string in `value`.
fn collect(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| collect(item, out)),
        Value::Object(map) => {
            for (key, item) in map {
                out.push(key.clone());
                collect(item, out);
            }
        }
        _ => {}
    }
}

/// Why an action's `runs` makes it unhashable. Only a composite or Docker action hashes: a
/// JavaScript action's files are read by Node, whatever their names. A Docker action's
/// `entrypoint` must be a shell, or left to the image, and the runner joins a Dockerfile `image`
/// to the action directory without bounding it (and builds it with that directory as the
/// context).
pub(super) fn runs_unhashable(runs: &Value) -> Option<&'static str> {
    let Value::Object(runs) = runs else {
        return Some("has no `runs` mapping");
    };
    match runs.get("using").and_then(Value::as_str) {
        Some("composite") => {}
        Some("docker") => {
            for key in ["entrypoint", "pre-entrypoint", "post-entrypoint"] {
                let shell =
                    |entrypoint: &str| matches!(entrypoint.rsplit('/').next(), Some("sh" | "bash"));
                if runs
                    .get(key)
                    .is_some_and(|value| !value.as_str().is_some_and(shell))
                {
                    return Some(
                        "sets a Docker entrypoint other than `sh` or `bash`, which may read its \
                         files as another language",
                    );
                }
            }
        }
        Some(using) if using.starts_with("node") => {
            return Some("is a JavaScript action, whose files Node reads whatever their names");
        }
        _ => return Some("isn't a composite or Docker action"),
    }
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

mod position;
mod reach;

#[cfg(test)]
mod tests;
