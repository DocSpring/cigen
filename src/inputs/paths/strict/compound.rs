//! Loops, `case`, `{ }` groups and function definitions. The grammar reads each in full, and
//! accepts it only if nothing inside changes directory or sets `errexit`: it then counts as one
//! command that doesn't move. A function's body is read where it's defined; since it can't move,
//! calling it can't either.

use super::carried::Placed;
use super::checks::{REFUSED, check_words};
use super::lex::Word;
use super::programs;
use super::{Frame, Kind, Move, Parser, Refusal, Stage};
use crate::inputs::paths::strict::why::Why;

/// Names a function may not take: calling one would look like a builtin cigen reads.
const RESERVED_NAMES: &[&str] = &[
    "cd", "pushd", "popd", "chdir", "set", "exit", "return", "time", "if", "then", "elif", "else",
    "fi", "while", "until", "for", "do", "done", "case", "esac", "in",
];

impl Parser<'_> {
    /// `while`, `until`, `for`, `case` or a `{ }` group, then its redirections.
    pub(super) fn compound(&mut self) -> Result<(), Refusal> {
        let at = self.at();
        let start = self.moves.len();
        match self.keyword() {
            Some("while" | "until" | "for") => self.repeated(Self::a_loop)?,
            Some("case") => self.maybe(Self::case)?,
            _ => self.group()?,
        }
        self.collapse(start, at)?;
        self.redirections()
    }

    /// A `while`, `until` or `for` loop.
    fn a_loop(&mut self) -> Result<(), Refusal> {
        match self.keyword() {
            Some("for") => self.for_loop(),
            _ => self.maybe(Self::while_loop),
        }
    }

    /// Reads what `read` reads, then, when it wrote a file, reads it again with that write
    /// known: a loop's second pass runs its commands after its first pass's writes
    /// (`for i in 1 2; do make; printf … > Makefile; done`).
    fn repeated(&mut self, read: fn(&mut Self) -> Result<(), Refusal>) -> Result<(), Refusal> {
        let (index, moves) = (self.index, self.moves.len());
        let (written, unseen) = (self.written.len(), self.unseen_write);
        read(self)?;
        if self.written.len() == written && self.unseen_write == unseen {
            return Ok(());
        }
        let end = self.index;
        self.index = index;
        self.moves.truncate(moves);
        read(self)?;
        debug_assert_eq!(self.index, end);
        Ok(())
    }

    /// `NAME() { LIST; }`, already past `NAME`.
    pub(super) fn function(&mut self, name: &Word, at: usize) -> Result<(), Refusal> {
        let reserved = RESERVED_NAMES.contains(&name.text.as_str())
            || REFUSED.iter().any(|(word, _)| *word == name.text);
        if !name.literal || reserved {
            return Err((Why::Function, at));
        }
        // A function named like a command cigen trusts (`cat() { xargs sh; }`, `xargs() { sh; }`)
        // would run in its place, and so would one named `find` before a `xargs rm` (#478).
        if programs::trusted(&name.text) || name.text == "find" {
            return Err((Why::FunctionNamedTrusted, at));
        }
        self.index += 1;
        if self.peek() != Some(&Kind::Op(")")) {
            return Err((Why::Function, at));
        }
        self.index += 1;
        self.skip_newlines();
        if self.peek() != Some(&Kind::Op("{")) {
            return Err((Why::FunctionBody, at));
        }
        let start = self.moves.len();
        let climbs = self.climbs.get_mut().len();
        // A function may run more than once, and after any write the step makes later: it's
        // read twice like a loop, and a call after a later write is refused (`after_write`).
        self.maybe(|parser| parser.repeated(Self::group))?;
        // It runs where it's called, which may be anywhere: a write in it that climbs (#551) can't
        // be placed. A script it runs is placed at each call instead (#622).
        let (scripts, others): (Vec<_>, Vec<_>) = (self.climbs.get_mut().drain(climbs..))
            .map(|(_, placed)| placed)
            .partition(Placed::placed_at_call);
        if !others.is_empty() {
            let others: Vec<_> = others.into_iter().map(|placed| (start, placed)).collect();
            return Err((super::carried::climbs_why(&others), at));
        }
        self.function_scripts.push((name.text.clone(), scripts));
        self.functions
            .push((name.text.clone(), self.written.len(), self.unseen_write));
        self.collapse(start, at)?;
        self.redirections()
    }

    /// Moves the climbs (`Carried::climbs`) of the moves from `from` on to the command at `to`.
    pub(super) fn climbs_to(&mut self, from: usize, to: usize) {
        for (index, _) in self.climbs.get_mut() {
            if *index >= from {
                *index = to;
            }
        }
    }

    /// Replaces the moves read since `start` with one command, or refuses if any of them moves
    /// or sets `errexit`.
    fn collapse(&mut self, start: usize, at: usize) -> Result<(), Refusal> {
        let moves_or_sets = self.moves[start..].iter().any(|step| {
            !matches!(
                step,
                Move::Command
                    | Move::End
                    | Move::And
                    | Move::Or
                    | Move::If
                    | Move::Then
                    | Move::Elif
                    | Move::Else
                    | Move::Fi
                    | Move::Open
                    | Move::Close
                    | Move::Exit
            )
        });
        if moves_or_sets {
            return Err((Why::MoveInLoop, at));
        }
        self.climbs_to(start, start);
        self.moves.truncate(start);
        self.moves.push(Move::Command);
        Ok(())
    }

    /// Expects the keyword `word` after a separator, and steps past it.
    fn expect(&mut self, word: &str, what: Why) -> Result<(), Refusal> {
        let separated = matches!(self.moves.last(), Some(Move::End));
        if self.keyword() != Some(word) || !separated {
            return Err((what, self.at()));
        }
        self.index += 1;
        Ok(())
    }

    /// `while LIST; do LIST; done` (and `until`).
    fn while_loop(&mut self) -> Result<(), Refusal> {
        self.index += 1;
        self.list()?;
        self.expect("do", Why::Loop)?;
        self.list()?;
        self.expect("done", Why::Loop)
    }

    /// `for NAME [in WORDS…]; do LIST; done`.
    fn for_loop(&mut self) -> Result<(), Refusal> {
        let at = self.at();
        self.index += 1;
        let name = match self.peek() {
            Some(Kind::Word(word)) if word.literal => word.clone(),
            _ => return Err((Why::Loop, at)),
        };
        self.index += 1;
        let mut words = vec![name];
        let listed = self.keyword() == Some("in");
        if listed {
            self.index += 1;
            while let Some(Kind::Word(word)) = self.peek() {
                words.push(word.clone());
                self.index += 1;
            }
        }
        check_words(&words, &[], at, &|text| self.rules.rooted(text))?;
        self.record_substituted(words.iter(), at)?;
        match self.peek() {
            Some(Kind::Op(";") | Kind::Newline) => self.index += 1,
            _ if self.keyword() == Some("do") => {}
            _ => return Err((Why::Loop, at)),
        }
        self.skip_newlines();
        self.moves.push(Move::End);
        self.expect("do", Why::Loop)?;
        let body = self.index;
        // Over literal words it runs at least once.
        let runs = listed && words.len() > 1 && words[1..].iter().all(|word| word.literal);
        match runs {
            true => self.list()?,
            false => self.maybe(Self::list)?,
        }
        if listed {
            self.record_counter(&words[0].text, &words[1..], body, self.index);
        }
        self.expect("done", Why::Loop)
    }

    /// `case WORD in [(]PATTERN[|PATTERN]…) LIST ;; … esac`.
    fn case(&mut self) -> Result<(), Refusal> {
        let at = self.at();
        self.index += 1;
        let Some(Kind::Word(subject)) = self.peek().cloned() else {
            return Err((Why::Case, at));
        };
        check_words(std::slice::from_ref(&subject), &[], at, &|text| {
            self.rules.rooted(text)
        })?;
        self.record_substituted(std::iter::once(&subject), at)?;
        self.index += 1;
        self.skip_newlines();
        if self.keyword() != Some("in") {
            return Err((Why::Case, at));
        }
        self.index += 1;
        loop {
            self.skip_newlines();
            if self.keyword() == Some("esac") {
                self.index += 1;
                return Ok(());
            }
            if self.peek() == Some(&Kind::Op("(")) {
                self.index += 1;
            }
            loop {
                let Some(Kind::Word(pattern)) = self.peek().cloned() else {
                    return Err((Why::CasePattern, self.at()));
                };
                check_words(std::slice::from_ref(&pattern), &[], at, &|text| {
                    self.rules.rooted(text)
                })?;
                // bash runs a pattern's substitutions to expand it (`$(sh $S))`, #499).
                self.record_substituted(std::iter::once(&pattern), at)?;
                self.index += 1;
                if self.peek() != Some(&Kind::Op("|")) {
                    break;
                }
                self.index += 1;
            }
            if self.peek() != Some(&Kind::Op(")")) {
                return Err((Why::CasePattern, self.at()));
            }
            self.index += 1;
            self.list()?;
            match self.peek() {
                Some(Kind::Op(";;")) => {
                    self.index += 1;
                    self.moves.push(Move::End);
                }
                _ if self.keyword() == Some("esac") => {}
                _ => return Err((Why::Case, self.at())),
            }
        }
    }

    /// `{ LIST; }`.
    fn group(&mut self) -> Result<(), Refusal> {
        let at = self.at();
        self.index += 1;
        self.list()?;
        if self.peek() != Some(&Kind::Op("}")) {
            return Err((Why::GroupNeverEnds, at));
        }
        self.index += 1;
        Ok(())
    }

    /// `if LIST; then LIST; [elif LIST; then LIST;]… [else LIST;] fi`.
    pub(super) fn if_command(&mut self) -> Result<(), Refusal> {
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
                _ => return Err((Why::If, at)),
            }
            self.index += 1;
        }
    }
}
