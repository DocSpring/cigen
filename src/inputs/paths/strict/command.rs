//! One command for the strict grammar: an `if`, a subshell, or a simple command.

use super::checks::{REFUSED, check_set, check_words};
use super::env_files;
use super::lex::Word;
use super::runner;
use super::{
    CHANGES_DIRECTORY, Frame, Kind, Move, Parser, Refusal, Stage, changes_directory_otherwise,
    directory_move, sets_errexit,
};
use crate::inputs::paths::ROOT;
use once_cell::sync::Lazy;
use regex::Regex;

/// Inside a command substitution, an expansion beside a `/`: its commands may open the path.
static BUILT_INSIDE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)^(?:\$\(|`).*(?:/[$`]|(?:\$[A-Za-z_]\w*|\$\{[^}]*\}|\$[0-9?#@*!$-]|\)|`)/)")
        .expect("a valid regex")
});

/// Where a command is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Context {
    Free,
    /// After `!`, which turns its success around
    Negated,
    /// After a `|`, in a subshell
    Piped,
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
            if restricted {
                return Err(("a subshell in a pipeline or after `!`", at));
            }
            self.index += 1;
            self.moves.push(Move::Open);
            self.frames.push(Frame::Subshell);
            self.list()?;
            if self.peek() != Some(&Kind::Op(")")) {
                return Err(("a subshell that never ends", self.at()));
            }
            self.index += 1;
            self.frames.pop();
            self.moves.push(Move::Close);
            return self.redirections();
        }
        if self.keyword() == Some("if") {
            if restricted {
                return Err(("an `if` in a pipeline or after `!`", at));
            }
            return self.if_command();
        }
        let compound = matches!(self.keyword(), Some("while" | "until" | "for" | "case"))
            || self.peek() == Some(&Kind::Op("{"));
        if compound {
            if restricted {
                return Err(("a loop, `case` or group in a pipeline or after `!`", at));
            }
            return self.compound();
        }
        self.simple(context)
    }

    /// `if LIST; then LIST; [elif LIST; then LIST;]… [else LIST;] fi`.
    fn if_command(&mut self) -> Result<(), Refusal> {
        self.index += 1;
        self.moves.push(Move::If);
        self.frames.push(Frame::If(Stage::Condition));
        loop {
            self.list()?;
            let at = self.at();
            let stage = self.frames.last().copied();
            let separated = self.moves.last() == Some(&Move::End);
            match (self.keyword(), stage) {
                (Some("then"), Some(Frame::If(Stage::Condition))) if separated => {
                    self.moves.push(Move::Then);
                    *self.frames.last_mut().expect("the if") = Frame::If(Stage::Branch);
                }
                (Some("elif"), Some(Frame::If(Stage::Branch))) if separated => {
                    self.moves.push(Move::Elif);
                    *self.frames.last_mut().expect("the if") = Frame::If(Stage::Condition);
                }
                (Some("else"), Some(Frame::If(Stage::Branch))) if separated => {
                    self.moves.push(Move::Else);
                }
                (Some("fi"), Some(Frame::If(Stage::Branch))) if separated => {
                    self.index += 1;
                    self.moves.push(Move::Fi);
                    self.frames.pop();
                    return self.redirections();
                }
                _ => return Err(("an `if` cigen can't read", at)),
            }
            self.index += 1;
        }
    }

    /// Redirections after a compound command, checked as a simple command's are.
    pub(super) fn redirections(&mut self) -> Result<(), Refusal> {
        let at = self.at();
        let mut redirects = Vec::new();
        while let Some(kind) = self.peek() {
            match kind {
                Kind::Redirect(redirect) => redirects.push(redirect.clone()),
                _ => break,
            }
            self.index += 1;
        }
        let targets: Vec<String> = redirects.iter().map(|r| r.target.text.clone()).collect();
        check_words(&[], &targets, at)?;
        if redirects
            .iter()
            .any(|r| self.builds_a_path(&r.target, r.reads))
        {
            return Err(("a path built from a variable", at));
        }
        Ok(())
    }

    /// Whether `word` reads a path built from a variable: when it `opens` a file, an expansion
    /// beside a `/` other than the workspace root (`$HOME/project` on CircleCI is only the
    /// root); anywhere, a command substitution holding one, which runs its commands.
    fn builds_a_path(&self, word: &Word, opens: bool) -> bool {
        let beside_a_slash = word.expansions.iter().any(|range| {
            let (before, after) = (&word.text[..range.start], &word.text[range.end..]);
            (before.ends_with('/') || after.starts_with('/'))
                && !self
                    .rules
                    .rooted(&word.text[range.start..])
                    .starts_with(ROOT)
        });
        let in_a_substitution = (word.expansions.iter())
            .any(|range| BUILT_INSIDE.is_match(&self.rules.rooted(&word.text[range.clone()])));
        in_a_substitution || opens && beside_a_slash
    }

    /// Assignments, a command word and its arguments, and redirections, in any order after the
    /// assignments.
    fn simple(&mut self, context: Context) -> Result<(), Refusal> {
        let restricted = context != Context::Free;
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
            return Err(("a command cigen can't read", at));
        }
        let targets: Vec<String> = redirects.iter().map(|r| r.target.text.clone()).collect();
        if self.peek() == Some(&Kind::Op("(")) {
            if restricted || words.len() != 1 || !targets.is_empty() {
                return Err(("a function cigen can't read", at));
            }
            return self.function(&words[0], at);
        }
        check_words(&words, &targets, at)?;
        // A path built from a variable (`sh ./$D/build.sh`, `< "$D/f"`) names a file cigen can't
        // tell. An assignment only stores it, `echo` and `printf` only print it, and an output
        // target only writes it. A write to `$GITHUB_ENV` or `$BASH_ENV` has its own check
        // (`env_files`).
        let env_write = (words.iter().map(|word| &word.text))
            .chain(&targets)
            .any(|text| env_files::mentions(text));
        let prints = matches!(words.first(),
            Some(word) if word.literal && matches!(word.text.as_str(), "echo" | "printf"));
        let built = words
            .iter()
            .any(|w| self.builds_a_path(w, !w.assignment && !prints))
            || redirects
                .iter()
                .any(|r| self.builds_a_path(&r.target, r.reads));
        if !env_write && built {
            return Err(("a path built from a variable", at));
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
                return Err(("a quoted command that changes directory", at));
            }
            // Only assignments or redirections
            self.moves.push(Move::Command);
            return Ok(());
        };
        // `time` runs the command after its options in this shell.
        while words[first].text == "time" && words[first].literal {
            first += 1;
            while words
                .get(first)
                .is_some_and(|word| word.text.starts_with('-'))
            {
                first += 1;
            }
            if first == words.len() {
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
        if let Some((_, what)) = REFUSED
            .iter()
            .find(|(word, _)| *word == named(&words[first]))
        {
            return Err((what, at));
        }
        if moves_elsewhere(Some(first)) {
            return Err(("a quoted command that changes directory", at));
        }
        let command = &words[first];
        if !command.literal {
            // With bash or sh, a command piped into another runs in a subshell, where whatever
            // it is can't move this shell.
            let piped = self.peek() == Some(&Kind::Op("|")) || context == Context::Piped;
            if piped && self.subshell_pipes {
                self.moves.push(Move::Command);
                return Ok(());
            }
            return Err(("a command word cigen can't read", at));
        }
        let name = if self.windows {
            command.text.to_ascii_lowercase()
        } else {
            command.text.clone()
        };
        if matches!(name.as_str(), "then" | "elif" | "else" | "fi" | "{" | "}") {
            return Err(("a keyword out of place", at));
        }
        if self.windows
            && [".ps1", ".bat", ".cmd"]
                .iter()
                .any(|end| name.ends_with(end))
        {
            return Err(("a script that may change directory", at));
        }
        if !prints
            && runner::runs_an_unnamed_script(&words[first..], &|text| self.rules.rooted(text))
        {
            return Err(("a script named by a variable", at));
        }
        let args: Vec<String> = words[first + 1..]
            .iter()
            .map(|word| self.rules.rooted(&word.text))
            .collect();
        let expanding_arg = words[first + 1..].iter().any(|word| word.expands);
        let is_move =
            matches!(name.as_str(), "cd" | "pushd" | "popd") || (self.windows && name == "chdir");
        let step = if matches!(name.as_str(), "exit" | "return") {
            Move::Exit
        } else if name == "set" {
            check_set(&words[first + 1..], at)?;
            sets_errexit(&name, &args).map_or(Move::Command, Move::Errexit)
        } else if changes_directory_otherwise(&name, &args)
            || (expanding_arg && DIRECTORY_PROGRAMS.contains(&name.as_str()))
        {
            return Err(("another command's directory option", at));
        } else if is_move {
            directory_move(&name, &args, self.windows).ok_or(("a move cigen doesn't follow", at))?
        } else {
            Move::Command
        };
        if restricted && step != Move::Command {
            return Err(("a move, `set` or `exit` in a pipeline or after `!`", at));
        }
        self.moves.push(step);
        Ok(())
    }
}
