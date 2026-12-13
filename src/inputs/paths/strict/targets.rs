//! The file a write's target names, when cigen can name it.

use super::Parser;
use super::lex::Word;
use crate::inputs::paths::ROOT;
use once_cell::sync::Lazy;
use regex::Regex;

/// `path`'s parts, with `.` and empty ones dropped and each `..` taking the one before it;
/// None when a `..` would leave where the path starts.
fn normalised(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// A relative `path` whose `..` climbs above where it starts (`../build/app`), with `.` and
/// empty parts dropped and each other `..` taking the part before it. Only the step walk knows
/// the directories the step runs in, so it decides whether the path stays in the project
/// (#551, `Carried::climbs`).
fn climbing(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/")).filter(|path| path.starts_with(".."))
}

/// A substitution that prints the directory above (`$(realpath ..)`, `$(cd .. && pwd)`) at the
/// start of `text`, written as the `..` it names (`../x`, #738's review).
pub(super) fn parent_substituted(text: &str) -> Option<String> {
    static PARENT: Lazy<Regex> = Lazy::new(|| {
        Regex::new(
            r"^(?:\$\((?:realpath|readlink\s+-[fem])\s+(?:--\s+)?\.\.\s*\)|\$\(\s*cd\s+\.\.\s*&&\s*pwd\s*\))(/.*)?$",
        )
        .expect("a valid regex")
    });
    let rest = PARENT
        .captures(text)?
        .get(1)
        .map_or("", |rest| rest.as_str());
    climbing(&format!("..{rest}"))
}

/// Whether `path`, as [`Parser::named`] gives it, climbs above the directory it's read from.
pub(super) fn climbs(path: &str) -> bool {
    path == ".." || path.starts_with("../")
}

/// Whether `text` has nothing left to expand or match.
/// `text` with each `${{ … }}` in it a placeholder token.
fn tokens_replaced(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        out.push_str(&rest[..start]);
        match rest[start..].find("}}") {
            Some(end) => {
                out.push_str("token");
                rest = &rest[start + end + 2..];
            }
            None => {
                rest = &rest[start..];
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn plain(text: &str) -> bool {
    !text.contains(['$', '`', '*', '?', '[', '{', '~', '\\'])
}

/// Whether `path` is a device a write to which leaves no file: the null device, the standard
/// streams, a descriptor or the terminal. `/dev/shm` is a directory of files.
pub(super) fn device(path: &str) -> bool {
    matches!(
        path,
        "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/tty"
    ) || path
        .strip_prefix("/dev/fd/")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Parser<'_> {
    /// The path a write's target `text` (`word`'s, or the part of it after `of=`) names, when
    /// cigen can name it: a path in the project (from the workspace root, or relative, without
    /// leaving it), a device, a temporary directory or a file in or under one (`/tmp`, `$RUNNER_TEMP/a/b`), or one
    /// directly in the home directory that isn't a dotfile (`$HOME/out.log`). None for any other
    /// target: one cigen can't see, or an absolute or home path where a program may look for
    /// itself or its configuration (`/home/runner/.cargo/bin/rustfmt`, `~/.gitconfig`).
    pub(super) fn named(&self, word: &Word, text: &str) -> Option<String> {
        // An expression whose value is a plain token (`${{ github.run_id }}`) holds no `/` and is
        // never `.` or `..`, so it names a file in the directory it stands in (#431).
        // Only in the project: a name carried to later steps outside it must be exact.
        let tokens = (super::expansions::token_only(word))
            .then(|| tokens_replaced(text))
            .filter(|named| !named.trim_matches(['"', '\'']).starts_with(['/', '~', '$']));
        let expands = word.expands && tokens.is_none();
        let text = tokens.as_deref().unwrap_or(text);
        let text = text.trim_matches(['"', '\'']);
        // `/etc/apt/./apt.conf.d/x`, `/etc//apt/…` and `..` name the file they lead to.
        let absolute = text
            .strip_prefix('/')
            .filter(|_| plain(text))
            .map(|rest| normalised(rest).map(|rest| format!("/{rest}")));
        let mut absolute = match absolute {
            Some(None) => return None,
            Some(Some(path)) => path,
            None => text.to_string(),
        };
        // A temporary directory itself (`tar -C /tmp`) is its root.
        let temporary_dirs = self.rules.temporary();
        if (temporary_dirs.iter()).any(|dir| dir.strip_suffix('/') == Some(absolute.as_str())) {
            absolute.push('/');
        }
        let text = absolute.as_str();
        if device(text) {
            return Some(text.to_string());
        }
        let rooted = self.rules.rooted(text);
        if let Some(rest) = rooted.strip_prefix(ROOT) {
            return plain(rest).then(|| normalised(rest)).flatten();
        }
        let home = ["~/", "$HOME/", "${HOME}/"]
            .iter()
            .find_map(|home| text.strip_prefix(home));
        if let Some(rest) = home {
            let name = normalised(rest)?;
            let in_home = !name.contains('/') && !name.starts_with('.') && !name.is_empty();
            return (plain(rest) && in_home).then(|| format!("~/{name}"));
        }
        let temporary = (temporary_dirs.iter())
            .find_map(|temp| text.strip_prefix(temp).map(|rest| (temp, rest)));
        if let Some((temp, rest)) = temporary {
            return plain(rest)
                .then(|| normalised(rest))
                .flatten()
                .map(|rest| format!("{temp}{rest}"));
        }
        if let Some(path) = super::system::listed(text).filter(|_| !expands && plain(text)) {
            return Some(path);
        }
        if expands || text.starts_with('/') || !plain(text) {
            return None;
        }
        normalised(text).or_else(|| climbing(text))
    }

    /// Whether `text` starts at the workspace root (`$GITHUB_WORKSPACE/`, `${{ github.workspace
    /// }}/`) and climbs above it (`$GITHUB_WORKSPACE/../.npmrc`, #731).
    pub(super) fn leaves_root(&self, text: &str) -> bool {
        self.rules.above_root(text)
    }

    /// Whether a write to `word` (named `path`) outside the project may change what a program
    /// runs, in this step or a later one, so the step is refused where it stands. A write outside
    /// the project is allowed only to a device, GitHub's files, a system file [`super::system`]
    /// allows with what's written, anything but a dotfile in or under a temporary directory
    /// (`/tmp/junit.xml`, `/tmp/artifacts/`, `$RUNNER_TEMP/out`), and a log or report directly in
    /// the home directory (`~/test.log`). Every name written there is carried into the job's later
    /// steps (`carried`). A target cigen can't name counts as outside, whatever its spelling: one
    /// built from a variable (`"$OUT"`), or a relative path that climbs out of the project
    /// (`../../../etc/apt/apt.conf.d/x`, `../../../.gitconfig`).
    pub(super) fn outside_write(
        &self,
        word: &Word,
        path: Option<&str>,
        content: Option<&str>,
    ) -> bool {
        if super::written::runner_target(word) {
            return false;
        }
        let Some(path) = path else {
            return true;
        };
        // Outside the project only if it climbs out of every directory the step may be in,
        // which the step walk checks.
        if climbs(path) {
            (self.climbs.borrow_mut()).push((
                self.moves.len(),
                super::carried::Placed::Climb(path.to_string()),
            ));
            return false;
        }
        let temporary = (self.rules.temporary().iter()).find_map(|temp| path.strip_prefix(temp));
        match temporary {
            Some(rest) => rest.split('/').any(|part| part.starts_with('.')),
            None if device(path) => false,
            None if path.starts_with("/etc/") => !super::system::harmless(path, content),
            // A log or report directly in the home directory (`~/test.log`); one deeper may be a
            // file a program reads unnamed (`~/.local/lib/…/entry_points.txt`, #602's review).
            None if path.starts_with(['/', '~', '$']) => !home_data(path),
            None => false,
        }
    }
}

/// Whether `path` is a log's, a report's or data's directly in the home directory (`~/test.log`,
/// `$HOME/test.log`).
fn home_data(path: &str) -> bool {
    ["~/", "$HOME/", "${HOME}/"]
        .iter()
        .find_map(|home| path.strip_prefix(home))
        .is_some_and(|name| !name.contains('/') && super::written::data_file(name))
}
