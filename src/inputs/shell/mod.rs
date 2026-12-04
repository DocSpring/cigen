//! Reading shell text for the commands it runs, to find the toolchains a narrowed job uses.
//! Every misreading errs towards including: a word wrongly taken for a command is unknown, so
//! the job gets every family; a family's command anywhere in the text counts, even outside a
//! command position.
use super::families::family_of_command;
use lines::{Heredoc, heredoc, hides_a_command, may_run_in_a_subshell, subshell_change};
use std::collections::BTreeSet;
use std::path::Path;
use syntax::{all_words, is_assignment, is_redirect_operator, segments, strip_comment, words};

mod arguments;
mod commands;
mod lines;
mod sed;
mod subcommands;
mod syntax;
mod words;

use words::{KEYWORDS_BEFORE_A_COMMAND, KEYWORDS_WITHOUT_A_COMMAND, PREFIXES, SHELLS};

/// What a piece of shell text showed.
#[derive(Debug, Clone, PartialEq)]
pub enum Seen {
    /// It runs a family's command: the family and where.
    Family(&'static str, String),
    /// It runs something cigen can't see into: why.
    Opaque(String),
}

/// Whether `program` (a path or a name, with or without arguments) is a POSIX shell.
pub fn is_shell(program: &str) -> bool {
    let first = program.split_whitespace().next().unwrap_or("");
    SHELLS.contains(&first.rsplit('/').next().unwrap_or(first))
}

pub struct Reader<'a> {
    root: &'a Path,
    visited: BTreeSet<String>,
    /// Scripts read, with the directory they were read in: a script's relative paths depend on it.
    read: BTreeSet<(String, Option<String>)>,
    /// The directory commands run in, relative to the root; `None` after a `cd` cigen can't follow.
    cwd: Option<String>,
    /// Whether the current line may run in a subshell (so a `cd` on it doesn't carry on), or
    /// the text defines functions (so a `cd` runs whenever they're called).
    unsure_of_cd: bool,
    pub seen: Vec<Seen>,
    /// Each family's command and the directory it ran in, relative to the root: its pins and
    /// lockfiles there (and above) are inputs too.
    pub dirs: BTreeSet<(&'static str, String)>,
}

/// Where a step's commands start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepDir<'a> {
    Root,
    /// A directory as the step names it, relative to the root.
    Named(&'a str),
}

impl<'a> Reader<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            visited: BTreeSet::new(),
            read: BTreeSet::new(),
            cwd: Some(String::new()),
            unsure_of_cd: false,
            seen: Vec::new(),
            dirs: BTreeSet::new(),
        }
    }

    /// Reads a step's shell text, run in `dir`. A directory cigen can't work out (a variable, one
    /// that isn't in the project) makes every script and toolchain the step runs opaque.
    pub fn step(&mut self, text: &str, origin: &str, dir: StepDir) {
        self.cwd = Some(String::new());
        match dir {
            StepDir::Root => {}
            StepDir::Named(dir) => self.change_directory(&[dir.to_string()]),
        }
        self.text(text, origin);
    }

    /// `word` as a path relative to the root (`""` for the root itself), if cigen knows where
    /// the commands run and the path stays inside the project.
    fn resolve(&self, word: &str) -> Option<String> {
        if word.starts_with('/') {
            return None;
        }
        let mut parts: Vec<&str> = self
            .cwd
            .as_ref()?
            .split('/')
            .filter(|p| !p.is_empty())
            .collect();
        for part in word.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                part => parts.push(part),
            }
        }
        Some(parts.join("/"))
    }

    /// `cd <dir>`: later relative paths resolve there. A directory cigen can't work out (a
    /// variable, `-`, `~`, none) means it no longer knows where they resolve.
    pub(super) fn change_directory(&mut self, args: &[String]) {
        self.cwd = match args
            .iter()
            .find(|arg| !arg.starts_with('-') || arg.as_str() == "-")
        {
            Some(dir) if !dir.contains(['$', '`', '~', '*', '?']) && dir != "-" => self
                .resolve(dir)
                .filter(|path| self.root.join(path).is_dir()),
            _ => None,
        };
    }

    /// The project files read so far (scripts the text runs, `package.json`): their contents
    /// decided what the job uses, so they're inputs.
    pub fn files_read(&self) -> &BTreeSet<String> {
        &self.visited
    }

    pub fn mark_read(&mut self, relative: &str) {
        self.visited.insert(relative.to_string());
    }

    pub fn opaque(&mut self, why: String) {
        self.seen.push(Seen::Opaque(why));
    }

    /// Reads shell text; `origin` says where it came from, for the reasons. Whatever the reader
    /// can't positively understand makes the job opaque.
    fn text(&mut self, text: &str, origin: &str) {
        for word in all_words(text) {
            if let Some(family) = family_of_command(word) {
                self.seen
                    .push(Seen::Family(family.name, format!("`{word}` in {origin}")));
            }
        }
        let joined = text.replace("\\\n", " ");
        let defines_functions = joined.lines().any(|line| {
            let code = strip_comment(line);
            code.trim_start().starts_with("function ") || code.replace("$()", "").contains("()")
        });
        let outer = self.unsure_of_cd;
        let mut subshells = 0;
        let mut body: Option<(String, bool, bool)> = None;
        for line in joined.lines() {
            if let Some((tag, quoted, strip_tabs)) = &body {
                let end = if *strip_tabs {
                    line.trim_start_matches('\t')
                } else {
                    line
                };
                if end == tag {
                    body = None;
                } else if !quoted && (line.contains("$(") || line.contains('`')) {
                    self.opaque(format!("a command inside a heredoc in {origin}"));
                }
                continue;
            }
            let code = strip_comment(line);
            match heredoc(code) {
                Heredoc::None => {}
                Heredoc::Start {
                    tag,
                    quoted,
                    strip_tabs,
                } => body = Some((tag, quoted, strip_tabs)),
                Heredoc::Unclear => self.opaque(format!(
                    "a `<<` in {origin} that isn't a heredoc cigen can read (a `<< parameter >>`?)"
                )),
            }
            if hides_a_command(code) {
                self.opaque(format!(
                    "a command inside `${{…}}` or `<(…)` in {origin}, which cigen doesn't read"
                ));
            }
            self.unsure_of_cd =
                outer || defines_functions || subshells > 0 || may_run_in_a_subshell(code);
            subshells = (subshells + subshell_change(code)).max(0);
            for segment in segments(code) {
                self.segment(&segment, origin);
            }
        }
        if let Some((tag, ..)) = body {
            self.opaque(format!(
                "a heredoc in {origin} that never ends (no `{tag}` line)"
            ));
        }
        self.unsure_of_cd = outer;
    }

    fn segment(&mut self, segment: &str, origin: &str) {
        let words = words(segment);
        let mut index = 0;
        while index < words.len() {
            let word = words[index].as_str();
            if is_assignment(word) || KEYWORDS_BEFORE_A_COMMAND.contains(&word) {
                index += 1;
            } else if is_redirect_operator(word) {
                index += 2;
            } else if word.starts_with('<') || word.starts_with('>') {
                index += 1;
            } else {
                break;
            }
        }
        let Some(command) = words.get(index) else {
            return;
        };
        let rest = &words[index + 1..];
        if KEYWORDS_WITHOUT_A_COMMAND.contains(&command.as_str()) {
            return;
        }
        if PREFIXES.contains(&command.as_str()) {
            // Which word is the command depends on each prefix's options, so every word after it
            // counts as one: a neutral word costs nothing, and an unknown one includes every family.
            for word in rest {
                let plain = word.starts_with('-')
                    || is_assignment(word)
                    || word
                        .chars()
                        .all(|c| c.is_ascii_digit() || ".smhd".contains(c));
                if !plain {
                    self.command(word, &[], origin);
                }
            }
            return;
        }
        self.command(command, rest, origin);
    }

    /// A script the text runs: shell scripts are read in turn; anything else can run anything.
    /// A script run in a `subshell` can't change the directory of the commands after it; a
    /// sourced one can.
    pub(super) fn file(&mut self, word: &str, origin: &str, subshell: bool) {
        if self.cwd.is_none() {
            return self.opaque(format!(
                "`{word}` in {origin}, after a `cd` cigen can't follow"
            ));
        }
        let Some(relative) = self
            .resolve(word)
            .filter(|path| !path.is_empty() && self.root.join(path).is_file())
        else {
            return self.opaque(format!(
                "`{word}` in {origin}, which isn't a file in the project"
            ));
        };
        self.visited.insert(relative.clone());
        if !self.read.insert((relative.clone(), self.cwd.clone())) {
            return;
        }
        let Ok(text) = std::fs::read_to_string(self.root.join(&relative)) else {
            return self.opaque(format!("`{relative}`, which isn't a text file"));
        };
        if !is_shell_script(&relative, &text) {
            return self.opaque(format!("`{relative}`, which isn't a shell script"));
        }
        let cwd = self.cwd.clone();
        self.text(&text, &format!("`{relative}`"));
        if subshell {
            self.cwd = cwd;
        }
    }
}

fn is_shell_script(path: &str, text: &str) -> bool {
    match text.lines().next().and_then(|line| line.strip_prefix("#!")) {
        Some(shebang) => {
            let mut words = shebang.split_whitespace();
            let first = words.next().unwrap_or("");
            let program = match first.rsplit('/').next() {
                Some("env") => words.find(|word| !word.starts_with('-')).unwrap_or(""),
                Some(name) => name,
                None => "",
            };
            is_shell(program)
        }
        None => path.ends_with(".sh") || path.ends_with(".bash"),
    }
}

#[cfg(test)]
mod tests;
