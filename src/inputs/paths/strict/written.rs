//! Files a step writes. A script built with `echo`, `printf` or `tee` (`echo "sh tools/$S.sh" >
//! gen.sh; sh gen.sh`) runs text cigen never sees, and so does a program that reads a file the
//! step wrote without being told (`make` reads `Makefile`, git `.git/config`, a variable naming
//! `$RUNNER_TEMP/ci.mk`).
//!
//! So writes are an allow-list. A write to a file cigen can prove no program reads to decide
//! what to run leaves the commands after it alone: a log or report in the project
//! ([`DATA_EXTENSIONS`], outside [`CONFIG_DIRECTORIES`]), a device, and GitHub's own files
//! (`$GITHUB_OUTPUT` and its kin, and the `$GITHUB_ENV` lines `env_files` reads). After any other
//! write (a script, a config file, anything outside the project, a target cigen can't see), every
//! later command but one that runs nothing is refused. The grammar also keeps every literal
//! target, and refuses a later command that names one unless it only reads or prints it.

use super::Parser;
use super::env_files::ENV_FILES;
use super::expansions;
use super::lex::{Redirect, Word};
use super::programs::runner_file;
use crate::inputs::paths::ROOT;

/// Why a command after a write that isn't [`harmless`] is refused.
pub(super) const WRITE: &str = "a command after a write to a file a program may read (anything but a log or report in the project)";

/// Extensions of files no program reads to decide what to run: logs, reports and data.
const DATA_EXTENSIONS: &[&str] = &[
    "log", "out", "txt", "csv", "tsv", "html", "htm", "md", "sarif", "lcov",
];

/// Files with a data extension that a program reads unnamed all the same.
const NOT_DATA: &[&str] = &["CMakeLists.txt", "requirements.txt", "constraints.txt"];

/// Directories whose files configure a program: git's (`.git/config`, `.git/hooks/*`), cargo's,
/// bundler's, and the tools that read `.config/`.
pub(super) const CONFIG_DIRECTORIES: &[&str] = &[".git", ".cargo", ".bundle", ".config", ".husky"];

/// Whether a write to `path` (as [`Parser::named`] gives it) leaves every program alone: a
/// device, or a log or report in the project, outside the directories that configure programs.
fn harmless(path: &str) -> bool {
    if path.starts_with("/dev/") {
        return true;
    }
    let outside = path.starts_with("~/") || path.starts_with('$') || path.starts_with('/');
    let in_config = path
        .split('/')
        .rev()
        .skip(1)
        .any(|directory| CONFIG_DIRECTORIES.contains(&directory));
    let data = file_name(path)
        .rsplit_once('.')
        .is_some_and(|(stem, extension)| {
            !stem.is_empty() && DATA_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
        });
    !outside && !in_config && data && !NOT_DATA.contains(&file_name(path))
}

/// Whether `path` is, or is in, one of [`CONFIG_DIRECTORIES`].
pub(super) fn in_config_directory(path: &str) -> bool {
    path.trim_start_matches("./")
        .split('/')
        .any(|part| CONFIG_DIRECTORIES.contains(&part))
}

/// GitHub's files for a step's outputs and summary, and the ones `env_files` reads.
const RUNNER_FILES: &[&str] = &["GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY", "GITHUB_STATE"];

/// A target whose file is GitHub's or one `env_files` reads, quoted or not (bash never splits
/// a redirection's target): no script runs from it. The grammar refuses a step that sets one
/// of these variables (`checks.rs`).
fn runner_target(word: &Word) -> bool {
    let text = word.text.trim_matches('"');
    runner_file(word)
        || RUNNER_FILES
            .iter()
            .chain(ENV_FILES)
            .any(|name| text == format!("${name}") || text == format!("${{{name}}}"))
}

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

/// Whether `text` has nothing left to expand or match.
fn plain(text: &str) -> bool {
    !text.contains(['$', '`', '*', '?', '[', '{', '~', '\\'])
}

/// The last part of a path, without a leading `./`.
fn file_name(text: &str) -> &str {
    text.rsplit('/').next().unwrap_or(text)
}

impl Parser<'_> {
    /// Keeps the files `redirects` write and, for `tee`, its arguments.
    pub(super) fn record_written(
        &mut self,
        name: Option<&str>,
        args: &[Word],
        redirects: &[Redirect],
    ) {
        let tee = (if name == Some("tee") { args } else { &[] })
            .iter()
            .filter(|word| !word.text.starts_with('-'));
        // `dd of=FILE` writes FILE.
        let dd: Vec<(&Word, &str)> = (if name == Some("dd") { args } else { &[] })
            .iter()
            .filter_map(|word| word.text.strip_prefix("of=").map(|text| (word, text)))
            .collect();
        // A descriptor (`>&2`) has no target.
        let targets: Vec<(&Word, &str)> = (redirects.iter().filter(|r| r.writes))
            .filter(|r| !r.target.text.is_empty())
            .map(|r| (&r.target, r.target.text.as_str()))
            .chain(tee.map(|word| (word, word.text.as_str())))
            .chain(dd)
            .collect();
        // A target in the workspace (`"$GITHUB_WORKSPACE/summary.log"`) is a file cigen can name.
        let targets: Vec<(&Word, Option<String>)> = targets
            .into_iter()
            .map(|(word, text)| (word, self.named(word, text)))
            .collect();
        if self.unseen_write.is_none() {
            self.unseen_write = targets.iter().find_map(|(word, path)| match path {
                _ if runner_target(word) => None,
                Some(path) if harmless(path) => None,
                _ => Some(WRITE),
            });
        }
        let written = targets
            .into_iter()
            .filter_map(|(_, path)| path)
            .filter(|path| !path.is_empty() && !path.starts_with("/dev/"))
            .map(|path| file_name(&path).to_string())
            .filter(|name| !name.is_empty() && !matches!(name.as_str(), "." | ".."));
        self.written.extend(written);
    }

    /// The path a write's target `text` (`word`'s, or the part of it after `of=`) names, when
    /// cigen can name it: a path in the project (from the workspace root, or relative, without
    /// leaving it), a device, a file in a temporary directory (`/tmp`, `$RUNNER_TEMP`), or one
    /// directly in the home directory that isn't a dotfile (`$HOME/out.log`). None for any other
    /// target: one cigen can't see, or an absolute or home path where a program may look for
    /// itself or its configuration (`/home/runner/.cargo/bin/rustfmt`, `~/.gitconfig`).
    fn named(&self, word: &Word, text: &str) -> Option<String> {
        let text = text.trim_matches(['"', '\'']);
        if text.starts_with("/dev/") && plain(text) {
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
        let temporary = ["$RUNNER_TEMP/", "${RUNNER_TEMP}/", "/tmp/"]
            .iter()
            .find_map(|temp| text.strip_prefix(temp).map(|rest| (temp, rest)));
        if let Some((temp, rest)) = temporary {
            return plain(rest)
                .then(|| normalised(rest))
                .flatten()
                .map(|rest| format!("{temp}{rest}"));
        }
        if word.expands || text.starts_with('/') || !plain(text) {
            return None;
        }
        normalised(text)
    }

    /// Refuses a command substitution after a write: its commands (`out=$(sh gen.sh)`,
    /// `echo "$(make -s)"`, `$(f)`) run as any command does, but the grammar reads only the
    /// text around them.
    pub(super) fn check_substitutions(
        &self,
        words: &[Word],
        redirects: &[Redirect],
        at: usize,
    ) -> Result<(), super::Refusal> {
        if self.written.is_empty() && self.unseen_write.is_none() {
            return Ok(());
        }
        let substitutes = |word: &Word| {
            word.expansions.iter().any(|range| {
                let text = &word.text[range.clone()];
                text.starts_with("$(") || text.starts_with('`')
            })
        };
        if words
            .iter()
            .chain(redirects.iter().map(|r| &r.target))
            .any(substitutes)
        {
            return Err(("a command substitution after a write", at));
        }
        Ok(())
    }

    /// Refuses a write, while a command sent to the background may still run, to anything but
    /// GitHub's files and a device: the command may run what the step writes after it in the
    /// text (`sh gen.sh & printf … > gen.sh`).
    pub(super) fn check_background_write(
        &self,
        name: Option<&str>,
        args: &[Word],
        redirects: &[Redirect],
        at: usize,
    ) -> Result<(), super::Refusal> {
        if !self.background {
            return Ok(());
        }
        let tee = (if name == Some("tee") { args } else { &[] })
            .iter()
            .filter(|word| !word.text.starts_with('-'));
        let writes = redirects
            .iter()
            .filter(|r| r.writes && !r.target.text.is_empty())
            .map(|r| &r.target)
            .chain(tee)
            .any(|word| {
                !runner_target(word) && !word.text.trim_matches(['"', '\'']).starts_with("/dev/")
            });
        if writes {
            return Err((
                "a write while a command sent to the background may still run (add `wait` first)",
                at,
            ));
        }
        Ok(())
    }

    /// The write cigen can't follow that keeps the command `name` from coming after it: any
    /// command but one that only reads or prints.
    pub(super) fn after_unseen_write(&self, name: &str) -> Option<&'static str> {
        self.unseen_write
            .filter(|_| !expansions::reads_without_running(name))
    }

    /// Whether `name` is a function the step defined before a write it made since.
    pub(super) fn calls_after_write(&self, name: &str) -> bool {
        self.functions.iter().any(|(function, written, unseen)| {
            function == name && (self.written.len() > *written || self.unseen_write != *unseen)
        })
    }

    /// Whether the command `name` with `args` and `redirects` names a file the step wrote, other
    /// than to read or print it.
    pub(super) fn runs_written(&self, name: &str, args: &[Word], redirects: &[Redirect]) -> bool {
        if self.written.is_empty() || expansions::reads_without_running(name) {
            return false;
        }
        let names_one = |text: &str| {
            text.split(|c: char| c.is_whitespace() || ";&|<>()=:,".contains(c))
                .any(|part| !part.is_empty() && self.written.iter().any(|w| w == file_name(part)))
        };
        std::iter::once(name)
            .chain(args.iter().map(|word| word.text.as_str()))
            .chain(
                redirects
                    .iter()
                    .filter(|r| r.reads)
                    .map(|r| r.target.text.as_str()),
            )
            .any(names_one)
    }
}
