//! The folders a write fills (#621): after `curl -o "$RUNNER_TEMP/dl/x.sh"`, a script given
//! `"$RUNNER_TEMP/dl"` may run what's in it. Each folder between a temporary root and the file is
//! noted as a path from that root (`runner_temp/dl`, `/tmp/dl`), so a later word naming it,
//! anything under it, or the root itself (a script may walk into `dl/`) counts as naming what was
//! written. A download into the project notes its folders too (`curl -o dl/x.sh`, #635's second
//! review), as every run of names ending where the file's folder does (`dl`, `a/b`, `b`), and the
//! project's root: a later word ending in one (`dl`, `./dl/`, `"$GITHUB_WORKSPACE/dl"`), or naming
//! the root (`.`, `"$GITHUB_WORKSPACE"`), counts.
//!
//! Both sides are compared as [`plain`] reads them: `//` collapsed, `.` parts dropped, ASCII case
//! ignored and `/private/tmp` read as `/tmp` (a macOS runner's file system ignores case, and
//! `/tmp` is a link there), and `${{ runner.temp }}` or `${{ github.workspace }}` read as the
//! variable. A short option's or `@` file's value is read from where a root starts in it
//! (`-I/tmp/dl`, `@/tmp/dl/args`), as `carried::path_text` reads one. A `..` under a root a folder
//! was noted in counts, wherever it leads: it may climb back in, or follow a link.

use regex::Regex;
use std::sync::LazyLock;

/// Temporary roots a step downloads into, as [`plain`] spells them.
const ROOTS: &[&str] = &["runner_temp/", "/tmp/"];

/// The project's root, as [`plain`] spells `$GITHUB_WORKSPACE`; a relative path starts there.
const WORKSPACE: &str = "github_workspace/";

/// The expressions that name a root in a local action's `run:`.
static EXPRESSIONS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\$\{\{\s*(runner\.temp|env\.runner_temp|github\.workspace|env\.github_workspace)\s*\}\}")
        .expect("a valid regex")
});

/// The runner's temporary directory written out: on a Linux or macOS runner, and in a container.
static RUNNER_TEMP_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(/(home|users)/runner/work|/__w)/_temp\b").expect("a valid regex")
});

/// The workspace written out (`/home/runner/work/<repo>/<repo>`), when both names agree.
static WORKSPACE_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:/(?:home|users)/runner/work|/__w)/([^/\s"']+)/([^/\s"']+)"#)
        .expect("a valid regex")
});

/// Any expression.
static ANY_EXPRESSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\$\{\{(.*?)\}\}").expect("a valid regex"));

/// Whether `text` holds an expression other than the bare forms [`spelled`] reads that mentions
/// the temporary directory or the workspace in any form (`format('{0}/dl', runner.temp)`,
/// `runner['temp']`, `runner.temp || '/x'`, `env['RUNNER_TEMP']`): it may name either root, or a
/// folder in one.
fn names_a_root(text: &str) -> bool {
    let rest = EXPRESSIONS.replace_all(text, "");
    ANY_EXPRESSION.captures_iter(&rest).any(|found| {
        let body = found[1].to_ascii_lowercase();
        (body.contains("runner") && body.contains("temp")) || body.contains("workspace")
    })
}

/// `text` with each expression naming a root written as its variable, and the workspace as the
/// grammar marks it (`crate::inputs::paths::ROOT`) as `$GITHUB_WORKSPACE`.
fn spelled(text: &str) -> String {
    let text = EXPRESSIONS.replace_all(text, |found: &regex::Captures| {
        match found[1].to_ascii_lowercase().contains("temp") {
            true => "$RUNNER_TEMP",
            false => "$GITHUB_WORKSPACE",
        }
    });
    let text = RUNNER_TEMP_PATH.replace_all(&text, "$$RUNNER_TEMP");
    let text = WORKSPACE_PATH.replace_all(&text, |found: &regex::Captures| {
        match found[1] == found[2] {
            true => "$GITHUB_WORKSPACE".to_string(),
            false => found[0].to_string(),
        }
    });
    text.replace(crate::inputs::paths::ROOT, "$GITHUB_WORKSPACE")
}

/// `text` as a path is compared: quotes, `$`, `{` and `}` taken out, ASCII lowercase, `//`
/// collapsed, `.` parts dropped and `/private/tmp` read as `/tmp`. A `..` stays.
pub(super) fn plain(text: &str) -> String {
    let text: String = (spelled(text).chars())
        .filter(|c| !matches!(c, '$' | '{' | '}' | '"' | '\''))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let mut parts: Vec<&str> = (text.split('/'))
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if text.starts_with('/') && parts.starts_with(&["private", "tmp"]) {
        parts.remove(0);
    }
    let mut path = parts.join("/");
    if text.starts_with('/') {
        path.insert(0, '/');
    }
    if text.ends_with('/') && !parts.is_empty() {
        path.push('/');
    }
    path
}

/// The root `text` is under (one of [`ROOTS`] or [`WORKSPACE`]) and its parts below it, if any. A
/// relative path is under the workspace; one that starts at another `/`, `~` or `$` is under none.
fn placed(text: &str) -> Option<(&'static str, Vec<String>)> {
    let path = plain(text);
    let parts = |rest: &str| -> Vec<String> {
        (rest.split('/'))
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect()
    };
    for root in ROOTS.iter().chain([&WORKSPACE]) {
        if let Some(rest) = format!("{path}/").strip_prefix(root) {
            return Some((*root, parts(rest)));
        }
    }
    let raw = spelled(text);
    let raw = raw.trim_matches(['"', '\'']);
    (!raw.starts_with(['/', '~', '$'])).then(|| (WORKSPACE, parts(&path)))
}

/// The folders under a temporary root that a file at `path` sits in (`$RUNNER_TEMP/a/b/x.sh`
/// gives `runner_temp/a` and `runner_temp/a/b`), each as a path from the root.
pub(in crate::inputs) fn folders(path: &str) -> Vec<String> {
    match placed(path) {
        Some((root, parts)) if root != WORKSPACE && !parts.contains(&"..".to_string()) => (1
            ..parts.len())
            .map(|end| format!("{root}{}", parts[..end].join("/")))
            .collect(),
        _ => Vec::new(),
    }
}

/// [`folders`] for a write, which notes the project's folders too: every run of names ending at
/// the file's folder (`a/b/x.sh` gives `a/b` and `b`), since it may have been written from a
/// directory a `cd` or a `working-directory` chose. A write whose content cigen can't see
/// (`unseen`, [`unseen_source`]) notes the root, as [`WORKSPACE`], and every run of names between
/// it and the file too (`a`), since a script given a parent may walk into the folder. One whose
/// content the hash covers (a copy of a project file, a redirect of a command's output) doesn't:
/// `cp .env.example .env` then `npx eslint .` reads (#635's fourth review).
pub(in crate::inputs) fn written_folders(path: &str, unseen: bool) -> Vec<String> {
    match placed(path) {
        Some((WORKSPACE, parts)) if !parts.contains(&"..".to_string()) => {
            let folder = &parts[..parts.len().saturating_sub(1)];
            let runs = (0..folder.len()).flat_map(|start| {
                let ends = if unseen { start + 1 } else { folder.len() };
                (ends..=folder.len())
                    .map(move |end| format!("{WORKSPACE}{}", folder[start..end].join("/")))
            });
            let root = unseen.then(|| WORKSPACE.to_string());
            root.into_iter().chain(runs).collect()
        }
        _ => folders(path),
    }
}

/// Whether the command `name` with the words `texts` writes content cigen can't see: a download
/// or a remote copy (a URL, scp's or rsync's `host:path`), or text from a path outside the project (`cat
/// /tmp/x.sh`, `dd if=/tmp/x.sh`, `cp ~/x .`), a value's path (`"$DIR/x"`), or a `tee`'s input.
pub(in crate::inputs) fn unseen_source(name: &str, texts: &[&str]) -> bool {
    if matches!(name, "curl" | "wget" | "tee") {
        return true;
    }
    texts.iter().any(|text| {
        let text = text.trim_matches(['"', '\'']);
        let value = text.split_once('=').map_or(text, |(_, value)| value);
        let value = value.trim_matches(['"', '\'']);
        let host = matches!(name, "scp" | "rsync")
            && value.split_once(':').is_some_and(|(host, _)| {
                !host.is_empty() && !host.contains('/') && !host.starts_with('-')
            });
        let workspace = ["$GITHUB_WORKSPACE", "${GITHUB_WORKSPACE}", "$PWD", "${PWD}"]
            .iter()
            .any(|start| value.starts_with(start));
        value.contains("://")
            || host
            || (value.starts_with(['/', '~']) && !value.starts_with("/dev/"))
            || (value.starts_with('$') && value.contains('/') && !workspace)
    })
}

/// Whether `text` names one of `folders`, a path under one under a temporary root, the root one
/// sits under, or a path with a `..` there.
pub(in crate::inputs) fn names_folder(folders: &[String], text: &str) -> bool {
    if folders.is_empty() {
        return false;
    }
    if names_a_root(text) {
        return true;
    }
    let text = spelled(text);
    let raw = text.split(|c: char| c.is_whitespace() || ";&|<>()=:,`\"'".contains(c));
    raw.filter(|word| !word.is_empty())
        .flat_map(candidates)
        .any(|candidate| names(folders, &candidate))
}

/// Whether the word `candidate` names one of `folders` ([`names_folder`]).
fn names(folders: &[String], candidate: &str) -> bool {
    let Some((root, parts)) = placed(candidate) else {
        return false;
    };
    let noted: Vec<&str> = (folders.iter())
        .filter_map(|folder| folder.strip_prefix(root))
        .collect();
    if noted.is_empty() {
        return false;
    }
    if parts.iter().any(|part| part == "..") {
        return true;
    }
    let path = parts.join("/");
    if root == WORKSPACE {
        // Only the folder itself, from wherever it was named: a path under it is a file the
        // project holds or the written file's own name, which `names_written` matches.
        // The root, however it's spelled (`.`, `./.`, `.//`, `"$GITHUB_WORKSPACE"`), when a write
        // noted it.
        let word = candidate.trim_matches(['"', '\'']);
        let dots = !word.is_empty() && word.chars().all(|c| matches!(c, '.' | '/'));
        let root_itself = noted.contains(&"")
            && parts.is_empty()
            && (dots || plain(candidate).starts_with("github_workspace"));
        return root_itself
            || noted.iter().any(|folder| {
                !folder.is_empty() && (path == *folder || path.ends_with(&format!("/{folder}")))
            });
    }
    path.is_empty()
        || noted.iter().any(|folder| {
            path == *folder
                || path
                    .strip_prefix(*folder)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
}

/// The paths a word may name: itself; for a short option or an `@` file (`-I/tmp/dl`,
/// `-d$RUNNER_TEMP/dl`, `@/tmp/dl/args`), its text from where a root starts; and for a short
/// option, its text after each letter (`-Idl`, `-qIdl`, `-Ddl`), as a project folder's value.
fn candidates(word: &str) -> Vec<String> {
    let mut found = vec![word.to_string()];
    let short = word.starts_with('-') && !word.starts_with("--");
    if short || word.starts_with('@') {
        let starts = ["$RUNNER_TEMP", "${RUNNER_TEMP}", "RUNNER_TEMP", "/"];
        if let Some(at) = starts.iter().filter_map(|start| word.find(start)).min() {
            found.push(word[at..].to_string());
        }
    }
    if short {
        found.extend(
            (word.char_indices().skip(2))
                .map(|(at, _)| word[at..].to_string())
                .filter(|rest| !rest.is_empty()),
        );
    }
    found
}
