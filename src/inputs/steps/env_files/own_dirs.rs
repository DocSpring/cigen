//! A script's own directory and the workspace, as the environment-file search reads them
//! (`scan.rs`): each spelling (`$(dirname "$0")`, `$GITHUB_ACTION_PATH`, `$GITHUB_WORKSPACE`)
//! is put as a path, and so is each variable set to one. A task runner's file names its own
//! directory too: make's `$(CURDIR)` in a makefile (where `make` runs, which is the makefile's
//! directory as cigen finds it), and Ruby's `__dir__` in a Rakefile or a `.rake` or `.rb` file
//! (#705).

use once_cell::sync::Lazy;
use regex::Regex;

/// Spellings of a script's or an action's own directory, and of the workspace.
const OWN_DIR: &[&str] = &[
    "$(cd \"$(dirname \"$0\")\" && pwd)",
    "$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)",
    "$(dirname \"${BASH_SOURCE[0]}\")",
    "$(dirname \"$BASH_SOURCE\")",
    "$(dirname \"$0\")",
    "$(dirname $0)",
    "${BASH_SOURCE%/*}",
    "${0%/*}",
    "${GITHUB_ACTION_PATH}",
    "$GITHUB_ACTION_PATH",
    "${{ github.action_path }}",
    "${{github.action_path}}",
];
const WORKSPACE: &[&str] = &[
    "${GITHUB_WORKSPACE}",
    "$GITHUB_WORKSPACE",
    "${{ github.workspace }}",
    "${{github.workspace}}",
];

/// make's working directory, in a makefile.
const CURDIR: &[&str] = &["$(CURDIR)", "${CURDIR}"];

/// Ruby's path from the file's own directory: `File.join(__dir__, "a", "b.sh")` (group 1 holds
/// the quoted parts) and `File.expand_path("a/b.sh", __dir__)` (group 2 or 3, by its quotes).
static RUBY_JOIN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r#"File\.join\(\s*__dir__\s*((?:,\s*(?:"[^"$#\\]*"|'[^'\\]*')\s*)+)\)"#,
        r#"|File\.expand_path\(\s*(?:"([^"$#\\]*)"|'([^'\\]*)')\s*,\s*__dir__\s*\)"#,
    ))
    .expect("a valid regex")
});

/// A quoted part of [`RUBY_JOIN`]'s list.
static RUBY_PART: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#""([^"]*)"|'([^']*)'"#).expect("a valid regex"));

/// Whether `file` is a makefile, which make reads `$(CURDIR)` in.
fn makefile(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    matches!(name, "Makefile" | "makefile" | "GNUmakefile") || name.ends_with(".mk")
}

/// Whether `file` is Ruby, where `__dir__` is the file's own directory.
fn ruby(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    matches!(name, "Rakefile" | "rakefile" | "Rakefile.rb")
        || name.ends_with(".rake")
        || name.ends_with(".rb")
}

/// `text` from `file` (`None`: a step's own text), in `dir`, with each spelling of the file's
/// own directory (`$(dirname "$0")`, an action's `$GITHUB_ACTION_PATH`, a makefile's
/// `$(CURDIR)`, Ruby's `__dir__`) and of the workspace put as a path, and each variable set to
/// one of them (`D="$(dirname "$0")"`) too.
pub(super) fn own_dirs_replaced(dir: &str, text: &str, file: Option<&str>) -> String {
    let own = if dir.is_empty() { "." } else { dir };
    let mut text = text.to_string();
    if file.is_some_and(makefile) {
        for spelling in CURDIR {
            if text.contains(spelling) {
                text = text.replace(spelling, own);
            }
        }
    }
    if file.is_some_and(ruby) && text.contains("__dir__") {
        text = ruby_dirs_replaced(own, &text);
    }
    for (spellings, path) in [(OWN_DIR, own), (WORKSPACE, ".")] {
        for spelling in spellings {
            if text.contains(spelling) {
                text = text.replace(spelling, path);
            }
        }
    }
    let assigned: Vec<String> = (text.lines())
        .filter_map(|line| {
            let line = line
                .trim()
                .trim_start_matches("export ")
                .trim_start_matches("local ");
            let (name, value) = line.split_once('=')?;
            let value = value.trim().trim_matches('"');
            let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            (plain && !name.is_empty() && (value == own || value == ".")).then(|| name.to_string())
        })
        .collect();
    for name in assigned {
        let path = if text.contains(&format!("{name}={own}"))
            || text.contains(&format!("{name}=\"{own}\""))
        {
            own
        } else {
            "."
        };
        text = text
            .replace(&format!("${{{name}}}"), path)
            .replace(&format!("${name}"), path);
    }
    text
}

/// Ruby's `__dir__` in `text` put as `own`: in a string (`"#{__dir__}/a.sh"`), and as the base of
/// `File.join` and `File.expand_path` with literal parts.
fn ruby_dirs_replaced(own: &str, text: &str) -> String {
    let text = RUBY_JOIN.replace_all(text, |captures: &regex::Captures| {
        let path = match captures.get(1) {
            Some(list) => (RUBY_PART.captures_iter(list.as_str()))
                .filter_map(|part| part.get(1).or_else(|| part.get(2)))
                .map(|part| part.as_str().trim_matches('/'))
                .collect::<Vec<_>>()
                .join("/"),
            None => (captures.get(2).or_else(|| captures.get(3)))
                .map_or("", |part| part.as_str())
                .trim_start_matches("./")
                .to_string(),
        };
        format!("\"{own}/{path}\"")
    });
    text.replace("#{__dir__}", own)
}
