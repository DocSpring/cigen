//! One command for the strict grammar: an `if`, a subshell, or a simple command.

use super::checks::{REFUSED, check_set, check_words};
use super::env_files;
use super::expansions;
use super::lex::Word;
use super::programs;
use super::{
    CHANGES_DIRECTORY, Kind, Move, Parser, Refusal, changes_directory_otherwise, directory_move,
    sets_errexit,
};
use crate::inputs::paths::ROOT;
use crate::inputs::paths::strict::why::Why;

/// Where a command is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Context {
    Free,
    /// After `!`, which turns its success around
    Negated,
    /// After a `|`, in a subshell; `after_find` when the command before the pipe is one plain
    /// `find` that keeps inside where it starts (`lists::confined_find_from`)
    Piped {
        after_find: bool,
    },
}

/// Programs whose options may run them in another directory: an expansion among their
/// arguments may be such an option.
const DIRECTORY_PROGRAMS: &[&str] = &["env", "make", "gmake", "git", "pnpm", "docker", "podman"];

impl Parser<'_> {
    /// A command. In a pipeline or after `!`, anything but a plain command is refused.
    pub(super) fn command(&mut self, context: Context) -> Result<(), Refusal> {
        let restricted = context != Context::Free;
        let at = self.at();
        if self.peek() == Some(&Kind::Op("(")) {
            return self.subshell(context, at);
        }
        if self.keyword() == Some("if") {
            if restricted {
                return Err((Why::IfInPipe, at));
            }
            return self.if_command();
        }
        let compound = matches!(self.keyword(), Some("while" | "until" | "for" | "case"))
            || self.peek() == Some(&Kind::Op("{"));
        if compound {
            if restricted {
                return Err((Why::CompoundInPipe, at));
            }
            return self.compound();
        }
        self.simple(context)
    }

    /// Assignments, a command word and its arguments, and redirections, in any order after the
    /// assignments.
    fn simple(&mut self, mut context: Context) -> Result<(), Refusal> {
        let mut restricted = context != Context::Free;
        let at = self.at();
        let start = self.index;
        let mut words: Vec<Word> = Vec::new();
        let mut redirects = Vec::new();
        while let Some(kind) = self.peek() {
            match kind {
                Kind::Redirect(redirect) => redirects.push(redirect.clone()),
                Kind::Word(word) => words.push(word.clone()),
                _ => break,
            }
            self.index += 1;
        }
        if self.index == start {
            return Err((Why::Command, at));
        }
        let targets: Vec<String> = redirects.iter().map(|r| r.target.text.clone()).collect();
        if self.peek() == Some(&Kind::Op("(")) {
            if restricted || words.len() != 1 || !targets.is_empty() {
                return Err((Why::Function, at));
            }
            return self.function(&words[0], at);
        }
        check_words(&words, &targets, at, &|text| self.rules.rooted(text))?;
        // A command substitution's commands are read as commands of the step (`record_substituted`,
        // on every path below), so a value cigen can't see in one is refused there, where it may
        // name a script, and stands where it can't (`$(basename "$dir")`).
        let rooted = |text: &str| self.rules.rooted(text);
        // A path built from a variable (`sh ./$D/build.sh`, `< "$D/f"`) names a file cigen can't
        // tell. An assignment only stores it, a command that runs nothing (`echo`, `test`, `rm`;
        // not a move, whose directory must be placed) only prints, tests or changes it, and an
        // output target only writes it. A write to `$GITHUB_ENV` or `$BASH_ENV` has its own check
        // (`env_files`).
        let env_write = (words.iter().map(|word| &word.text))
            .chain(&targets)
            .any(|text| env_files::mentions(text));
        let unseen_word = |word: &Word| expansions::unseen(word, &rooted);
        // A program on the allow-list (`programs`) takes values cigen can't see.
        let lead = words.iter().position(|word| !word.assignment);
        let allowed = lead.is_some_and(|lead| {
            words[lead].literal
                && programs::takes_unseen(&words[lead].text, &words[lead + 1..], &unseen_word)
        });
        let prints = allowed
            || matches!(words.first(), Some(word) if word.literal
            && expansions::runs_nothing(&word.text)
            && !matches!(word.text.as_str(), "cd" | "pushd" | "popd"));
        if !env_write && self.builds_unknown_path(&words, &redirects, prints) {
            return Err((Why::BuiltPath, at));
        }
        // A move in any other word (a quoted script, a substitution, an alias) changes where
        // that word's own commands find their files.
        let moves_elsewhere = |skip: Option<usize>| {
            words.iter().enumerate().any(|(index, word)| {
                Some(index) != skip && CHANGES_DIRECTORY.is_match(&self.rules.rooted(&word.text))
            })
        };
        let Some(mut first) = words.iter().position(|word| !word.assignment) else {
            if moves_elsewhere(None) {
                return Err((Why::QuotedMove, at));
            }
            // Only assignments or redirections. What one reads is a command's output in
            // `$(< "$F")`, so a file cigen can't see may be a script it runs (`sh -c "$(<$F)"`).
            if redirects
                .iter()
                .any(|r| r.reads && expansions::unseen(&r.target, &rooted))
            {
                return Err((Why::Unseen, at));
            }
            self.check_exports(&words, at)?;
            self.check_substitutions(&words, &redirects, at)?;
            self.check_background_write(None, &[], &redirects, at)?;
            self.record_written(None, &[], &redirects, None, at)?;
            self.record_substituted(words.iter().chain(redirects.iter().map(|r| &r.target)), at)?;
            self.moves.push(Move::Command);
            return Ok(());
        };
        // `time` runs the command after its options in this shell, and a `!` there negates it
        // (`time -p ! cd a`), as one where a command starts does.
        while words[first].text == "time" && words[first].literal {
            first += 1;
            while words
                .get(first)
                .is_some_and(|word| word.text.starts_with('-'))
            {
                first += 1;
            }
            if words
                .get(first)
                .is_some_and(|word| word.literal && word.text == "!")
            {
                if restricted {
                    return Err((Why::BangAfterTime, at));
                }
                context = Context::Negated;
                restricted = true;
                first += 1;
            }
            if first == words.len() {
                // `time -$(sh $S)`: its options are words with substitutions too.
                self.check_substitutions(&words, &redirects, at)?;
                self.record_substituted(
                    words.iter().chain(redirects.iter().map(|r| &r.target)),
                    at,
                )?;
                self.moves.push(Move::Command);
                return Ok(());
            }
        }
        let named = |word: &Word| {
            if self.windows {
                word.text.to_ascii_lowercase()
            } else {
                word.text.clone()
            }
        };
        // `command -v tmux` looks a program up, as `type` does (#613).
        let lookup = super::proven::lookup(&words[first..]);
        if let Some((_, what)) = (REFUSED.iter()).find(|(word, _)| *word == named(&words[first]))
            && !lookup
        {
            return Err((*what, at));
        }
        if moves_elsewhere(Some(first)) {
            return Err((Why::QuotedMove, at));
        }
        let command = &words[first];
        // A command word that expands names a program cigen can't see, in a pipe or not. A
        // quoted path (`"./tools/x.sh"`) is the same path unquoted (#665); a quoted name without
        // a `/` (`"fi"`, `"cd"`) stays refused.
        let quoted_path = command.only_quoted && command.text.contains('/');
        if !command.literal && !quoted_path {
            return Err((Why::CommandWord, at));
        }
        let name = if self.windows {
            command.text.to_ascii_lowercase()
        } else {
            command.text.clone()
        };
        if matches!(name.as_str(), "then" | "elif" | "else" | "fi" | "{" | "}") {
            return Err((Why::KeywordOutOfPlace, at));
        }
        let (name, rest) = match lookup {
            true => ("type".to_string(), &words[first + 2..]),
            false => (name, &words[first + 1..]),
        };
        // Running a script the job wrote or a temporary directory holds is said first, whatever
        // else refuses the command: cigen knows it runs what it never saw (ruling (b) of #626).
        if super::carried::runs_temporary(&name, rest, self.fetched) {
            return Err((Why::RunsTemporary, at));
        }
        if self.foreign && super::carried::runs_outside(&name, rest, self.rules) {
            return Err((Why::RunsAfterForeign, at));
        }
        // A build tool reading a build file the job wrote runs it as `sh` a written script (#659),
        // by itself, by a path (`/usr/bin/make`) or as a word another program may run (`nice make`,
        // `flock l make`).
        let builds_written = self.builds_written(super::unwrap::base(&name))
            || (!expansions::reads_without_running(&name)
                && (rest.iter()).any(|word| self.builds_written(super::unwrap::base(&word.text))));
        if self.runs_written_script(&name, rest) || builds_written {
            return Err((Why::RunsWritten, at));
        }
        let after_find = matches!(context, Context::Piped { after_find: true });
        programs::check(&name, rest, at, &unseen_word, after_find)?;
        let filter = super::inline::proven_filter(&name, rest, &rooted);
        self.check_piped(&name, rest, &redirects, context, filter, at)?;
        self.check_exports(&words, at)?;
        self.check_substitutions(&words, &redirects, at)?;
        // A substitution's commands run before this one does.
        self.record_substituted(words.iter().chain(redirects.iter().map(|r| &r.target)), at)?;
        if let Some(why) = self.after_unseen_write(&name) {
            return Err((why, at));
        }
        if self.calls_after_write(&name) {
            return Err((Why::FunctionAfterWrite, at));
        }
        // Its assignments too: `MAKEFILES=out.mk make` reads a file it doesn't run by name.
        if self.names_restored(&words, &redirects) {
            return Err((Why::NamesRestored, at));
        }
        if self.runs_written(&name, &words, &redirects) || self.exports_written(&words, &redirects)
        {
            return Err((Why::RunsWritten, at));
        }
        self.check_programs_after_writes(&name, rest, at)?;
        self.taint_artifacts(&name, rest);
        self.note_script(command, &name, rest);
        if self.windows
            && [".ps1", ".bat", ".cmd"]
                .iter()
                .any(|end| name.ends_with(end))
        {
            return Err((Why::WindowsScript, at));
        }
        let args: Vec<String> = words[first + 1..]
            .iter()
            .map(|word| self.rules.rooted(&word.text))
            .collect();
        // The workspace root before a path (`"$GITHUB_WORKSPACE"`) is no option.
        // A number as an option's value (`make -j$(nproc)`) is no directory.
        let known_here = self.known();
        let known = |index: usize| super::proven::known_place(&words, index, &known_here);
        let expanding_arg = (words[first + 1..].iter().enumerate()).any(|(index, word)| {
            word.expands
                && !known(first + 1 + index)
                && !self.rules.rooted(&word.text).starts_with(ROOT)
                && !expansions::number_value(&name, &words[first + 1..], index)
        });
        let is_move =
            matches!(name.as_str(), "cd" | "pushd" | "popd") || (self.windows && name == "chdir");
        // Before git's `-C`, which `changes_directory_otherwise` refuses for less.
        if name == "git" {
            let texts: Vec<&str> = args.iter().map(String::as_str).collect();
            super::git::refuse_submodule_moves(&texts, at)?;
        }
        let step = if matches!(name.as_str(), "exit" | "return") {
            Move::Exit
        } else if name == "set" {
            check_set(&words[first + 1..], at)?;
            sets_errexit(&name, &args).map_or(Move::Command, Move::Errexit)
        } else if changes_directory_otherwise(&name, &args)
            || (expanding_arg && !allowed && DIRECTORY_PROGRAMS.contains(&name.as_str()))
        {
            return Err((Why::DirectoryOption, at));
        } else if is_move {
            directory_move(&name, &args, self.windows).ok_or((Why::Move, at))?
        } else {
            Move::Command
        };
        // A value cigen doesn't see may name a script wherever it stands, except in a command
        // that runs nothing (`expansions`); a proven filter's own arguments are its program text.
        // A filter's single-quoted program or pattern is its own text (#1095).
        let program = super::program_text::positions(&name, rest);
        let unknown = super::proven::unknown(&words, rest, &self.known(), &program);
        if !allowed
            && expansions::names_unseen(&name, &words[first], &unknown, &redirects, filter, &rooted)
        {
            return Err((Why::Unseen, at));
        }
        // Whether a file matches decides what the step does next, wherever it stands (a
        // substitution's commands are read here too): the walk hashes the glob.
        if expansions::lists_files(&name, rest) {
            self.listed.push(rest[1].text.clone());
        }
        if restricted && step != Move::Command {
            return Err((Why::MoveInPipe, at));
        }
        if name == "wait" {
            self.background = false;
        }
        self.record_place_assignments(&words[..first], at)?;
        self.record_writes(&name, rest, &redirects, at)?;
        self.moves.push(step);
        Ok(())
    }
}
