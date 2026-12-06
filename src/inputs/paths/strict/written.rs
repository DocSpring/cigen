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
];

/// Whether writing `path` changes what a program runs without the step naming it again: a
/// [`CONFIG_FILES`] name, or cargo's configuration (`.cargo/config.toml`, `.cargo/config`).
fn configures_a_program(path: &str) -> bool {
    let name = file_name(path);
    CONFIG_FILES.contains(&name)
        || (matches!(name, "config" | "config.toml") && path.contains(".cargo/"))
}

/// A target whose file is GitHub's or one `env_files` reads: no script runs from it.
fn runner_target(word: &Word) -> bool {
    runner_file(word)
        || ENV_FILES.iter().any(|name| {
            let text = word.text.trim_matches('"');
            text == format!("${name}") || text == format!("${{{name}}}")
        })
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

    /// The path a write's target `text` (`word`'s, or the part of it after `of=`) names: as
    /// written, or, when it expands, the rest of a path from the workspace root with nothing more
    /// to expand. None for one cigen can't name.
    fn named(&self, word: &Word, text: &str) -> Option<String> {
        let text = text.trim_matches(['"', '\'']);
        if !word.expands {
            return Some(text.to_string());
        }
        let rooted = self.rules.rooted(text);
        let rest = rooted.strip_prefix(ROOT)?.trim_start_matches('/');
        (!rest.contains(['$', '`', '*', '?', '[', '{', '~'])).then(|| rest.to_string())
    }

    /// The write cigen can't follow that keeps the command `name` from coming after it: any
    /// command but one that only reads or prints.
    pub(super) fn after_unseen_write(&self, name: &str) -> Option<&'static str> {
        self.unseen_write
            .filter(|_| !expansions::reads_without_running(name))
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
