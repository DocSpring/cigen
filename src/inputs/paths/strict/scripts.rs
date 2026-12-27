//! The scripts a command runs by path (#622). The step walk hashes a script the step names only
//! when it's a file CI's checkout has, so one outside the project (`sh ../other/x.sh`), or one
//! git doesn't track, was run but never hashed, and a change to it left the job skipping. Each
//! is noted here for the step walk, which checks it from every place the command may run in
//! (`Placed::Script`, `Placed::Ran`, `steps/scripts.rs`) and makes the job always run when it
//! can't be hashed.

use super::Parser;
use super::carried::Placed;
use super::lex::Word;
use super::{programs, unwrap};

impl Parser<'_> {
    /// Notes the script `name` with `rest` runs: a shell's script file (`sh tools/x.sh`, through
    /// a wrapper or not), or a path run as the command word (`./bin/x`). Either must be a file
    /// the job's hash reads. Sourcing is refused before this (`Why::Source`).
    pub(super) fn note_script(&mut self, command: &Word, name: &str, rest: &[Word]) {
        let here = self.moves.len();
        let (program, args) = unwrap::unwrapped(name, rest).unwrap_or((name, rest));
        let placed = if programs::is_shell(program) {
            shell_script(args)
                .and_then(|word| self.script_path(word, true))
                .map(Placed::Script)
        } else if name.contains('/') {
            self.script_path(command, false).map(Placed::Ran)
        } else {
            None
        };
        if let Some(placed) = placed {
            self.climbs.get_mut().push((here, placed));
        }
        // A program file jq reads, for the step walk to read (#1096).
        let programs = super::jq_modules::program_files(name, rest).into_iter();
        (self.climbs.get_mut())
            .extend(programs.map(|file| (here, Placed::JqProgram(self.rules.rooted(&file)))));
        // A function runs its scripts where it's called (the last definition of the name).
        let called = (self.function_scripts.iter().rev())
            .find(|(function, _)| function == name || function == program);
        if let Some((_, scripts)) = called {
            let scripts: Vec<_> = scripts
                .iter()
                .map(|placed| (here, placed.clone()))
                .collect();
            self.climbs.get_mut().extend(scripts);
        }
    }

    /// `word` as a path from the project, when it's one the step walk can check: literal, and
    /// not absolute (a program the image holds, as `/usr/bin/env` is). `home` takes a path under
    /// `~/` too, which is outside the project.
    fn script_path(&self, word: &Word, home: bool) -> Option<String> {
        if !word.literal && (!word.expansions.is_empty() || word.glob || word.braced) {
            return None;
        }
        let path = self.rules.rooted(&word.text);
        let absolute = path.starts_with('/') || path.starts_with('\\');
        let tilde = path.starts_with('~');
        (!absolute && (home || !tilde)).then_some(path)
    }
}

/// The script file a shell with `args` runs: its first operand, past its options (`-e`, `-o
/// pipefail`, `--norc`). None when it reads its commands from `-c`'s text or standard input
/// (`-s`, or no operand).
fn shell_script(args: &[Word]) -> Option<&Word> {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text.as_str();
        if text == "--" {
            return words.next();
        }
        if matches!(text, "-o" | "+o" | "-O" | "+O" | "--rcfile" | "--init-file") {
            words.next();
            continue;
        }
        if let Some(flags) = text.strip_prefix('-').or_else(|| text.strip_prefix('+')) {
            if text.starts_with("--") {
                continue;
            }
            if flags.contains('c') || flags.contains('s') {
                return None;
            }
            // Each `o` or `O` in a cluster takes the next word (`-eo pipefail`).
            for _ in flags.chars().filter(|flag| matches!(flag, 'o' | 'O')) {
                words.next();
            }
            continue;
        }
        return Some(word);
    }
    None
}
