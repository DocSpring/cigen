//! What an action may reach outside its own directory, which cigen doesn't follow: any use of
//! the action path but a literal file under it that a shell runs, in its metadata or any of its
//! files, a path a file computes (`..`, `$0`, `caller`), any action but a composite or Docker
//! one, a Docker entrypoint other than a shell, and a Dockerfile outside the directory. Each
//! makes the job unhashable.

use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::path::{Component, Path};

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

/// An expression reading the environment (`${{ env.X }}`), which GitHub pastes into a step's
/// text before the shell reads it, as it does an input: an `env:` that holds an input makes it
/// any code.
static ENV_EXPRESSION: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\$\{\{[^}]*\benv\s*[.\[]").expect("a valid regex"));

/// What, after a placed `cd` into the action directory, carries that directory on in a file the
/// action runs there: `pwd`, `$PWD` (and `OLDPWD`), `dirs`, or an expansion that computes a path
/// from a variable (`${X/a/b}`, `${X:1}`, `${!X}`).
static MOVED_PLACE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\bpwd\b|PWD|\bdirs\b").expect("a valid regex"));

/// What an action's metadata reaches through its action path, once every mention is placed.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Reached {
    /// The files outside the action's directory, as git paths from the project root.
    pub(super) files: Vec<String>,
    /// Whether a step changes into the action's directory, so the action's files run there.
    pub(super) moved: bool,
}

/// Why the action's metadata may reach outside its directory through its action path. An
/// allowlist over the whole action: every mention of the action path, in any spelling, must be
/// placed in the action's own directory (`reach`). A plain spelling followed by `/` and a literal
/// relative path that a shell runs names that file (`sh "${{ github.action_path }}/run.sh"`),
/// and from a step's `run:` it may climb with `..` to a file elsewhere in `root`; as the whole
/// target of a step's leading `cd`, it moves the rest of that step there, which may then hold
/// only literal words. Nothing else in the metadata may compute a path (`..`, `dirname`,
/// `realpath`, `readlink`, a `%`, `#`, `/` or offset expansion), paste an input or the
/// environment into a step (`${{ inputs.x }}`, `${{ env.X }}`; an input in a step's `env:` only
/// sets a variable), or name the action path any other way (an assignment, a write to
/// `$GITHUB_ENV`, a `working-directory`, more in the same word). When in doubt, the job runs.
///
/// A file reached outside `dir` is checked as the action's own files are (`readable`,
/// `file_escapes`), and returned as a git path, to be hashed.
pub(super) fn escapes(metadata: &Value, dir: &Path, root: &Path) -> Result<Reached, &'static str> {
    const WHY: &str = "uses its action path in a way cigen can't place";
    const FILE: &str = "reaches a file through its action path that isn't a shell script cigen \
                        can read for paths, or that computes a path";
    let (runs, others) = split(metadata);
    let reach = reach::reached(&runs, &others, dir, root).ok_or(WHY)?;
    if runs
        .iter()
        .chain(&others)
        .any(|text| MENTION.is_match(text))
    {
        let pasted = INPUT.is_match(&text(&without_step_env(metadata)))
            || runs
                .iter()
                .chain(&others)
                .any(|text| ENV_EXPRESSION.is_match(text));
        if pasted {
            return Err(WHY);
        }
    }
    let mut files = Vec::new();
    for file in &reach.files {
        let text = std::fs::read(file)
            .ok()
            .and_then(|bytes| readable(file, &bytes))
            .ok_or(FILE)?;
        if file_escapes(&text, dir) || (reach.moved && moved_escapes(&text)) {
            return Err(FILE);
        }
        files.push(reach::git_path(file, root).ok_or(WHY)?);
    }
    Ok(Reached {
        files,
        moved: reach.moved,
    })
}

/// Whether any key or string in `value` mentions the action path, in any spelling.
pub(super) fn mentions(value: &Value) -> bool {
    MENTION.is_match(&text(value))
}

/// Whether a file the action runs in its own directory, after a placed `cd`, may carry that
/// directory on (`MOVED_PLACE`).
pub(super) fn moved_escapes(text: &str) -> bool {
    MOVED_PLACE.is_match(text) || reach::EXPANSION_COMPUTED.is_match(text)
}

/// The metadata's steps' `run:` texts, and every other key and string in it.
fn split(metadata: &Value) -> (Vec<String>, Vec<String>) {
    let mut others = metadata.clone();
    let mut runs = Vec::new();
    if let Some(Value::Array(steps)) = others.pointer_mut("/runs/steps") {
        for step in steps {
            if let Value::Object(step) = step
                && let Some(Value::String(run)) = step.remove("run")
            {
                runs.push(run);
            }
        }
    }
    let mut strings = Vec::new();
    collect(&others, &mut strings);
    (runs, strings)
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
