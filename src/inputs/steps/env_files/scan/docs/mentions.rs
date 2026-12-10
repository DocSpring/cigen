//! Whether a documentation file is mentioned only where nothing runs it (#556 round 13): in a
//! comment, as an argument of a program that only reads it (`grep`, `cat`, `awk` without `-f`),
//! or in a variable that reaches only such places. Each place the doc's text can then flow to is
//! judged the same way: a pipe into the next program, a redirect into a file or a variable (and
//! every later mention of that file or variable), and a command substitution's place in the
//! command around it. Anything else runs it or may (a command word, a copy, a runner file's
//! `include`, an environment value, a program cigen doesn't know), and the doc is read whole.

mod lex;
mod stage;
#[cfg(test)]
mod tests;

use lex::{Line, split, stages};
use stage::Stage;

/// Programs that read a file without running its text.
const READ_ONLY: &[&str] = &[
    "cat",
    "head",
    "tail",
    "wc",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "diff",
    "cmp",
    "ls",
    "test",
    "[",
    "[[",
    "git",
    "prettier",
    "markdownlint",
    "markdownlint-cli2",
    "echo",
    "printf",
    "awk",
    "gawk",
    "mawk",
    "nawk",
    "sed",
    "gsed",
    "cksum",
    "sha256sum",
    "sha1sum",
    "md5sum",
    "sort",
    "uniq",
    "cut",
    "tr",
    "rm",
    "touch",
    "stat",
];

/// Words that may come before a command's program.
const OPENERS: &[&str] = &[
    "if", "then", "elif", "else", "do", "while", "until", "!", "{", "(", "time",
];

/// Whether every mention of `file` (by its last path part) in `text` is in a place known not to
/// run it, and there is one.
pub(super) fn code_only(text: &str, file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    Judge {
        text,
        visiting: Vec::new(),
    }
    .name(name)
}

struct Judge<'a> {
    text: &'a str,
    /// The files and variables being judged: a mention of one inside its own judgment (a file
    /// written back to the doc it was read from) is judged where it stands.
    visiting: Vec<String>,
}

impl Judge<'_> {
    fn name(&mut self, name: &str) -> bool {
        let at = mentions(self.text, name, false);
        !at.is_empty() && self.all(format!("file:{name}"), at)
    }

    /// A shell variable, which reaches only where it's expanded unless it's exported.
    fn variable(&mut self, name: &str) -> bool {
        let exported = regex::Regex::new(&format!(
            r"(?m)\b(?:export|declare\s+-\w*x\w*|typeset\s+-\w*x\w*)\b[^\n;&|]*\b{name}\b"
        ))
        .is_ok_and(|exports| exports.is_match(self.text));
        !exported && self.all(format!("var:{name}"), mentions(self.text, name, true))
    }

    fn all(&mut self, key: String, at: Vec<usize>) -> bool {
        if self.visiting.contains(&key) {
            return true;
        }
        if self.visiting.len() >= 16 {
            return false;
        }
        self.visiting.push(key);
        let safe = at.into_iter().all(|at| self.safe(at));
        self.visiting.pop();
        safe
    }

    /// Whether the mention at byte `at` of the text is in a place known not to run it.
    fn safe(&mut self, at: usize) -> bool {
        let start = self.text[..at].rfind('\n').map_or(0, |found| found + 1);
        let end = self.text[at..]
            .find('\n')
            .map_or(self.text.len(), |found| at + found);
        let line = Line::lex(&self.text[start..end]);
        self.place(&line, at - start)
    }

    fn place(&mut self, line: &Line, pos: usize) -> bool {
        if line.commented(pos) {
            return true;
        }
        // The innermost command substitution holding the mention, or the whole line.
        let region = (line.regions.iter())
            .filter(|region| region.start <= pos && pos < region.end)
            .max_by_key(|region| region.start);
        let (from, to) = region.map_or((0, line.text.len()), |region| (region.start, region.end));
        let shape = line.masked(from, to);
        let segment = split(&shape, from, to, pos);
        let stages = stages(&shape, segment);
        let Some(index) = stages.iter().position(|&(a, b)| a <= pos && pos <= b) else {
            return false;
        };
        let parsed: Vec<Stage> = stages
            .iter()
            .map(|&(a, b)| Stage::parse(line, &shape, a, b))
            .collect();
        let stage = &parsed[index];
        if stage
            .output_targets
            .iter()
            .any(|(a, b)| *a <= pos && pos <= *b)
        {
            return true;
        }
        if let Some((name, _)) =
            (stage.assignments.iter()).find(|(_, (a, b))| *a <= pos && pos <= *b)
        {
            let name = name.clone();
            return stage.program.is_none() && self.variable(&name);
        }
        // The program reading it (a mention as the program word names no read-only program),
        // and where the text read may flow: the later programs of the pipeline, the files and
        // variables written, and the command around a substitution.
        for later in &parsed[index..] {
            if !later.reads_only(line) {
                return false;
            }
            for &(a, b) in &later.output_targets {
                if !self.target(line.text[a..b].trim_matches(['"', '\''])) {
                    return false;
                }
            }
        }
        region.is_none_or(|region| self.place(line, region.open))
    }

    /// A redirect's target: a device, a variable or a file, judged by its own mentions.
    fn target(&mut self, target: &str) -> bool {
        if target.starts_with("/dev/") || target.chars().all(|c| c.is_ascii_digit() || c == '-') {
            return true;
        }
        let bare = target
            .trim_start_matches('$')
            .trim_start_matches('{')
            .trim_end_matches('}');
        if target.starts_with('$')
            && !bare.is_empty()
            && bare.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return self.variable(bare);
        }
        !target.contains(['$', '`', '(', '*', '?'])
            && self.name(target.rsplit('/').next().unwrap_or(target))
    }
}

/// Where `word` is mentioned in `text`: as a file name, or as a variable expanded (`$NAME`,
/// `${NAME}`, `${NAME:-x}`).
fn mentions(text: &str, word: &str, variable: bool) -> Vec<usize> {
    let name_char = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut found = Vec::new();
    for (at, _) in text.match_indices(word) {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        if variable {
            let start = match (before, text[..at].strip_suffix('{')) {
                (Some('$'), _) => at - 1,
                (Some('{'), Some(rest)) if rest.ends_with('$') => at - 2,
                _ => continue,
            };
            if !after.is_some_and(name_char) {
                found.push(start);
            }
        } else if !before.is_some_and(|c| name_char(c) || c == '-' || c == '.')
            && !after.is_some_and(|c| name_char(c) || c == '-')
        {
            found.push(at);
        }
    }
    found
}
