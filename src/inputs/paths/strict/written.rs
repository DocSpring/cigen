//! Files a step writes and then runs: a script built with `echo`, `printf` or `tee` (`echo "sh
//! tools/$S.sh" > gen.sh; sh gen.sh`) runs text cigen never sees. The grammar keeps the literal
//! targets of output redirections and `tee`, and refuses a later command that names one unless
//! it only reads or prints it.
//!
//! Two writes it can't follow that way: one to a target it can't see (`> $T`, where `$T` may be
//! `gen.sh`), and one to a file a program reads without being told ([`CONFIG_FILES`]: `make`
//! reads `Makefile`, cargo `.cargo/config.toml`). After either, every later command but one that
//! runs nothing is refused. GitHub's own files (`$GITHUB_OUTPUT` and its kin, and the
//! `$GITHUB_ENV` lines `env_files` reads) are no such write.

use super::Parser;
use super::env_files::ENV_FILES;
use super::expansions;
use super::lex::{Redirect, Word};
use super::programs::runner_file;
use crate::inputs::paths::ROOT;

/// Files a program reads without being named, where a step's write can make it run a script:
/// build files (`make`, `just`, `task`, `rake`, cargo, Go, npm and its kin) and the
/// configuration that sets what they run.
const CONFIG_FILES: &[&str] = &[
    "Makefile",
    "makefile",
    "GNUmakefile",
    "justfile",
    "Justfile",
    ".justfile",
    "Taskfile.yml",
    "Taskfile.yaml",
    "Rakefile",
    "Cargo.toml",
    "build.rs",
    "rust-toolchain",
    "rust-toolchain.toml",
    "go.mod",
    "go.work",
    "package.json",
    ".npmrc",
    ".yarnrc",
    ".yarnrc.yml",
    "pnpm-workspace.yaml",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "tox.ini",
    "conftest.py",
    ".env",
    ".envrc",
    "Gemfile",
    "mise.toml",
    ".mise.toml",
    ".tool-versions",
    ".pnpmfile.cjs",
    ".gitattributes",
];

/// Directories whose files configure a program: git's (`.git/config`, `.git/hooks/*`), cargo's,
/// bundler's, and the tools that read `.config/`.
const CONFIG_DIRECTORIES: &[&str] = &[".git", ".cargo", ".bundle", ".config", ".husky"];

/// Whether writing `path` changes what a program runs without the step naming it again: a
/// [`CONFIG_FILES`] name, or a file in one of [`CONFIG_DIRECTORIES`].
fn configures_a_program(path: &str) -> bool {
    CONFIG_FILES.contains(&file_name(path))
        || path
            .split('/')
            .rev()
            .skip(1)
            .any(|directory| CONFIG_DIRECTORIES.contains(&directory))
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
        let targets: Vec<(&Word, &str)> = (redirects.iter().filter(|r| !r.reads))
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
                None if !runner_target(word) => {
                    Some("a command after a write to a file cigen can't name")
                }
                Some(path) if configures_a_program(path) => {
                    Some("a command after a write to a file a program reads unnamed")
                }
                _ => None,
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
            text.split(|c: char| c.is_whitespace() || ";&|<>()".contains(c))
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
