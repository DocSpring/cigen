//! Files a step writes. A script built with `echo`, `printf` or `tee` (`echo "sh tools/$S.sh" >
//! gen.sh; sh gen.sh`) runs text cigen never sees, and so does a program that reads a file the
//! step wrote without being told (`make` reads `Makefile`, git `.git/config`, a variable naming
//! `$RUNNER_TEMP/ci.mk`).
//!
//! So writes are an allow-list. A write to a file cigen can prove no program reads to decide
//! what to run leaves the commands after it alone: a log or report in the project
//! ([`harmless`], outside [`CONFIG_DIRECTORIES`]), a device, and GitHub's own files
//! (`$GITHUB_OUTPUT` and its kin, and the `$GITHUB_ENV` lines `env_files` reads). After any other
//! write (a script, a config file, anything outside the project, a target cigen can't see), every
//! later command but one that runs nothing is refused. The grammar also keeps every literal
//! target, and refuses a later command that names one unless it only reads or prints it.

use super::carried::Placed;
use super::env_files::ENV_FILES;
use super::expansions;
use super::lex::{Redirect, Word};
use super::programs::runner_file;
use super::{Parser, Refusal};
use crate::inputs::paths::strict::why::Why;

mod harmless;
mod sort;

pub(super) use harmless::{data_file, harmless, in_config_directory};

/// Why a command after a write that isn't [`harmless`] is refused.
pub(super) const WRITE: Why = Why::AfterWrite;

/// Programs that read build files cigen doesn't, which can include any other file.
const BUILD_TOOLS: &[&str] = &["make", "gmake", "cmake", "ninja", "just", "task", "rake"];

/// GitHub's files for a step's outputs and summary, and the ones `env_files` reads.
const RUNNER_FILES: &[&str] = &["GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY", "GITHUB_STATE"];

/// A target whose file is GitHub's or one `env_files` reads, quoted or not (bash never splits
/// a redirection's target): no script runs from it. The grammar refuses a step that sets one
/// of these variables (`checks.rs`).
pub(super) fn runner_target(word: &Word) -> bool {
    let text = word.text.trim_matches('"');
    runner_file(word)
        || RUNNER_FILES
            .iter()
            .chain(ENV_FILES)
            .any(|name| text == format!("${name}") || text == format!("${{{name}}}"))
}

/// The last part of a path, without a leading `./`.
pub(super) fn file_name(text: &str) -> &str {
    text.rsplit('/').next().unwrap_or(text)
}

impl Parser<'_> {
    /// Keeps the files `redirects` write and, for `tee`, its arguments. `printed` is what the
    /// command prints when cigen saw all of it, which goes into its redirections; `tee` writes
    /// what the pipe hands it.
    pub(super) fn record_written(
        &mut self,
        name: Option<&str>,
        args: &[Word],
        redirects: &[Redirect],
        printed: Option<&str>,
        at: usize,
    ) -> Result<(), super::Refusal> {
        let tee = (if name == Some("tee") { args } else { &[] })
            .iter()
            .filter(|word| !word.text.starts_with('-'));
        // `dd of=FILE` writes FILE.
        let dd: Vec<(&Word, &str)> = (if name == Some("dd") { args } else { &[] })
            .iter()
            .filter_map(|word| word.text.strip_prefix("of=").map(|text| (word, text)))
            .collect();
        // `sort -o FILE` and `uniq IN OUT` write a file themselves.
        let filter: Vec<(&Word, &str)> = match name {
            Some("sort") => sort::sort_outputs(args),
            Some("uniq") => (args.iter())
                .filter(|word| word.text == "-" || !word.text.starts_with('-'))
                .skip(1)
                .map(|word| (word, word.text.as_str()))
                .collect(),
            _ => Vec::new(),
        };
        // A descriptor (`>&2`) has no target. Each target comes with what goes into it, when
        // cigen saw all of it.
        // A `<` on `tee` itself (`… | tee f < g`) replaces the pipe, so it writes g instead.
        let piped = (!redirects.iter().any(|redirect| redirect.stdin))
            .then(|| self.piped.clone())
            .flatten();
        let targets: Vec<(&Word, &str, Option<&str>)> = (redirects.iter().filter(|r| r.writes))
            .filter(|r| !r.target.text.is_empty())
            .map(|r| (&r.target, r.target.text.as_str(), printed))
            .chain(tee.map(|word| (word, word.text.as_str(), piped.as_deref())))
            .chain(dd.into_iter().map(|(word, text)| (word, text, None)))
            .chain(filter.into_iter().map(|(word, text)| (word, text, None)))
            .collect();
        // A target in the workspace (`"$GITHUB_WORKSPACE/summary.log"`) is a file cigen can name.
        let targets: Vec<(&Word, Option<String>, Option<&str>)> = targets
            .into_iter()
            .map(|(word, text, content)| (word, self.named(word, text), content))
            .collect();
        // Text cigen didn't see all of, into a system file any text may go into
        // (`echo "$ip db" | sudo tee -a /etc/hosts`): what it leaves differs between runs (#564).
        let unseen = |(_, path, content): &&(&Word, Option<String>, Option<&str>)| {
            content.is_none() && path.as_deref().is_some_and(super::system::any_content)
        };
        let seen = name
            .and_then(|name| self.reads_project_text(name, args, redirects))
            .or_else(|| {
                (name == Some("tee"))
                    .then(|| self.tee_reads_seen(redirects))
                    .flatten()
            });
        if targets.iter().any(|target| unseen(&target)) {
            let Some(files) = seen else {
                return Err((Why::UnseenContent, at));
            };
            // Seen only if each is a file the job's hash reads, from where this command runs.
            let here = self.moves.len();
            (self.climbs.get_mut())
                .extend(files.into_iter().map(|file| (here, Placed::Text(file))));
        }
        // A write outside the project that a program may run or read later, in this step or
        // another: refused where it stands, even as the step's last command.
        // What it writes there is carried all the same: a later step that runs it runs what
        // cigen never saw (`apt-get -c /etc/apt/apt.conf.d/x`).
        let climbs = self.climbs.get_mut().len();
        if (targets.iter())
            .any(|(word, path, content)| self.outside_write(word, path.as_deref(), *content))
        {
            for (word, path, _) in &targets {
                self.note_outside(word, path.as_deref());
            }
            return Err((self.outside_why(name, args, &targets), at));
        }
        let named = targets.iter().filter_map(|(_, path, _)| path.clone());
        self.fetched_climbs(name, args, climbs, named);
        // A write into a directory that configures a program (`> .git/hooks/pre-commit`) changes
        // what a later command runs, as a copy there does (#499).
        if (targets.iter()).any(|(word, ..)| in_config_directory(&self.rules.rooted(&word.text))) {
            return Err((Why::ConfigDirectory, at));
        }
        for (word, path, _) in &targets {
            self.note_outside(word, path.as_deref());
        }
        // A target cigen can't name, or named by a token (`out-${{ github.job }}.sh`), leaves later
        // steps unfollowed (#500).
        let unnamed = (targets.iter()).any(|(word, path, _)| {
            !runner_target(word) && (path.is_none() || super::expansions::token_only(word))
        });
        if unnamed && self.unnamed_write.is_none() {
            self.unnamed_write = Some(at);
        }
        if self.unseen_write.is_none() {
            self.unseen_write = targets.iter().find_map(|(word, path, content)| match path {
                _ if runner_target(word) => None,
                // A name with a token in it (`out-${{ github.job }}.log`) is no name a later
                // command can be matched against (#488's review).
                _ if super::expansions::token_only(word) => Some(WRITE),
                Some(path) if path.starts_with("/etc/") => {
                    (!super::system::harmless(path, *content)).then_some(WRITE)
                }
                Some(path) if harmless(path) => None,
                _ => Some(WRITE),
            });
        }
        let paths: Vec<String> = (targets.into_iter())
            .filter_map(|(_, path, _)| path)
            .filter(|path| !path.is_empty() && !super::targets::device(path))
            .collect();
        let written = (paths.iter())
            .map(|path| file_name(path).to_string())
            .filter(|name| !name.is_empty() && !matches!(name.as_str(), "." | ".."));
        self.written.extend(written);
        // The folders it fills, which a later word may name (#621): under a temporary root, and
        // in the project (`cat x > dl/x.sh`, `dd of=dl/x.sh`, #635's reviews).
        let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
        // A pipe hands it what cigen didn't see (`gh api x | jq . > dl/x.sh`), or its own words
        // do (#635's fifth review).
        let unseen = (self.after_bar && self.piped.is_none() && self.piped_seen.is_none())
            || name.is_some_and(|name| super::carried::unseen::unseen_source(name, &texts));
        self.written.extend(
            (paths.iter()).flat_map(|path| super::carried::folders::written_folders(path, unseen)),
        );
        Ok(())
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
        if self.written.is_empty() && self.carried.is_empty() && self.unseen_write.is_none() {
            return Ok(());
        }
        // After a log or report only, one that doesn't name it runs what it did before.
        let follows = |text: &str| self.unseen_write.is_some() || self.names_written(text);
        let substitutes = |word: &Word| {
            word.expansions.iter().any(|range| {
                let text = &word.text[range.clone()];
                (text.starts_with("$(") || text.starts_with('`')) && follows(text)
            })
        };
        if words
            .iter()
            .chain(redirects.iter().map(|r| &r.target))
            .any(substitutes)
        {
            return Err((Why::SubstitutionAfterWrite, at));
        }
        Ok(())
    }

    /// The write cigen can't follow that keeps the command `name` from coming after it: any
    /// command but one that only reads or prints.
    pub(super) fn after_unseen_write(&self, name: &str) -> Option<Why> {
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
        if (self.written.is_empty() && self.carried.is_empty())
            || expansions::reads_without_running(name)
        {
            return false;
        }
        std::iter::once(name)
            .chain(args.iter().map(|word| word.text.as_str()))
            .chain(
                redirects
                    .iter()
                    .filter(|r| r.reads)
                    .map(|r| r.target.text.as_str()),
            )
            .any(|text| self.names_written(text))
    }

    /// Whether some part of `text` holds the name of a file the step wrote, wherever it stands
    /// in the part (`make -fout.mk`, `--rules=out.txt`).
    pub(super) fn names_written(&self, text: &str) -> bool {
        text.split(|c: char| c.is_whitespace() || ";&|<>()=:,\"'`$".contains(c))
            .any(|part| {
                !part.is_empty()
                    && (self.written.iter().any(|name| part.contains(name.as_str()))
                        || self.names_carried(part))
            })
            || super::carried::folders::names_folder(&self.written_folders(), text)
    }

    /// Why the build tool `name` is refused after a write, if it is. One that reads a build file
    /// the step or an earlier one wrote (`shuf a -o Makefile; make`) runs a file cigen never saw,
    /// as `sh gen.sh` after a write to `gen.sh` does (#659). Any other build tool after a write,
    /// a log's included, may run it: a committed build file may include it (`include out.txt` in a
    /// Makefile).
    pub(super) fn build_after_write(&self, name: &str) -> Option<Why> {
        if self.builds_written(name) {
            return Some(Why::RunsWritten);
        }
        (!self.written.is_empty() && BUILD_TOOLS.contains(&name)).then_some(Why::BuildAfterWrite)
    }

    /// Whether the build tool `name` reads, without being told, a build file the step or an
    /// earlier one wrote (`make` a `Makefile`, `cargo` a `Cargo.toml`).
    pub(super) fn builds_written(&self, name: &str) -> bool {
        use super::carried::across::reads_unasked;
        reads_unasked(name, &self.written) || reads_unasked(name, &self.carried)
    }

    /// Refuses the program a wrapper or a path runs (`nice make`, `/usr/bin/make`) where the
    /// command word itself would be refused after a write.
    pub(super) fn check_after_write(&self, program: &str, at: usize) -> Result<(), Refusal> {
        if self.builds_written(program) {
            return Err((Why::RunsWritten, at));
        }
        if let Some(why) = self.after_unseen_write(program) {
            return Err((why, at));
        }
        if let Some(why) = self.build_after_write(program) {
            return Err((why, at));
        }
        Ok(())
    }
}
