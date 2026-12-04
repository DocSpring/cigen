//! Reading shell text for the commands it runs, to find the toolchains a narrowed job uses.
//! Every misreading errs towards including: a word wrongly taken for a command is unknown, so
//! the job gets every family; a family's command anywhere in the text counts, even outside a
//! command position.
use super::families::family_of_command;
use std::collections::BTreeSet;
use std::path::Path;
use syntax::{
    all_words, heredoc_tag, is_assignment, is_redirect_operator, segments, strip_comment,
};

mod syntax;
mod words;

use words::{KEYWORDS_BEFORE_A_COMMAND, KEYWORDS_WITHOUT_A_COMMAND, NEUTRAL, PREFIXES, SHELLS};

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
    pub seen: Vec<Seen>,
}

impl<'a> Reader<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            visited: BTreeSet::new(),
            read: BTreeSet::new(),
            cwd: Some(String::new()),
            seen: Vec::new(),
        }
    }

    /// Reads a step's shell text, run in `dir` as the step names it (relative to the root, or
    /// the root when `None`). A directory cigen can't work out makes every script it runs opaque.
    pub fn step(&mut self, text: &str, origin: &str, dir: Option<&str>) {
        self.cwd = Some(String::new());
        if let Some(dir) = dir {
            self.change_directory(&[dir.to_string()]);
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
    fn change_directory(&mut self, args: &[String]) {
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

    /// Reads shell text; `origin` says where it came from, for the reasons.
    fn text(&mut self, text: &str, origin: &str) {
        for word in all_words(text) {
            if let Some(family) = family_of_command(word) {
                self.seen
                    .push(Seen::Family(family.name, format!("`{word}` in {origin}")));
            }
        }
        let joined = text.replace("\\\n", " ");
        let mut heredoc: Option<String> = None;
        for line in joined.lines() {
            if let Some(tag) = &heredoc {
                if line.trim() == tag {
                    heredoc = None;
                } else if line.contains("$(") || line.contains('`') {
                    self.opaque(format!("a command inside a heredoc in {origin}"));
                }
                continue;
            }
            heredoc = heredoc_tag(line);
            for segment in segments(strip_comment(line)) {
                self.segment(&segment, origin);
            }
        }
    }

    fn segment(&mut self, segment: &str, origin: &str) {
        let words: Vec<String> = segment
            .split_whitespace()
            .map(|word| word.trim_matches(|c| c == '"' || c == '\'').to_string())
            .filter(|word| !word.is_empty())
            .collect();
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

    fn command(&mut self, word: &str, args: &[String], origin: &str) {
        if word.starts_with('$') {
            return self.opaque(format!("a command from a variable (`{word}`) in {origin}"));
        }
        if family_of_command(word).is_some() {
            return; // counted by the scan of every word
        }
        if SHELLS.contains(&word) {
            return self.shell(word, args, origin);
        }
        if word == "cd" {
            return self.change_directory(args);
        }
        if word == "pushd" || word == "popd" {
            self.cwd = None;
            return;
        }
        if word == "source" || word == "." {
            return match args.first() {
                Some(file) => self.file(file, origin, false),
                None => self.opaque(format!("`{word}` without a file in {origin}")),
            };
        }
        if NEUTRAL.contains(&word) {
            if word == "find" {
                let mut after_exec = args
                    .iter()
                    .skip_while(|arg| !matches!(arg.as_str(), "-exec" | "-execdir" | "-ok"));
                if let Some(run) = after_exec.nth(1) {
                    self.command(run, &[], origin);
                }
            }
            return;
        }
        // A bare word runs from `PATH`, even when a file of that name is in the directory.
        if word.contains('/') {
            return self.file(word, origin, true);
        }
        self.opaque(format!("`{word}` in {origin}, which cigen can't see into"));
    }

    fn shell(&mut self, shell: &str, args: &[String], origin: &str) {
        if args.iter().any(|arg| arg == "-c") {
            return self.opaque(format!("`{shell} -c` in {origin}"));
        }
        match args.iter().find(|arg| !arg.starts_with('-')) {
            Some(file) => self.file(file, origin, true),
            None => self.opaque(format!("`{shell}` reading its input in {origin}")),
        }
    }

    /// A script the text runs: shell scripts are read in turn; anything else can run anything.
    /// A script run in a `subshell` can't change the directory of the commands after it; a
    /// sourced one can.
    fn file(&mut self, word: &str, origin: &str, subshell: bool) {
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
