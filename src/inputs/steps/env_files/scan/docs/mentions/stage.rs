//! One simple command of a pipeline: its program, its assignments and where its output goes.

use super::lex::Line;
use super::{OPENERS, READ_ONLY};

/// One simple command: its program word, the assignments before it, and where its output goes.
pub(super) struct Stage {
    pub(super) program: Option<(usize, usize)>,
    pub(super) name: String,
    pub(super) words: Vec<(usize, usize)>,
    pub(super) assignments: Vec<(String, (usize, usize))>,
    pub(super) output_targets: Vec<(usize, usize)>,
    pub(super) from: usize,
    pub(super) to: usize,
}

impl Stage {
    pub(super) fn parse(line: &Line, shape: &[u8], from: usize, to: usize) -> Self {
        let mut tokens = Vec::new();
        let mut i = from;
        while i < to {
            if shape[i].is_ascii_whitespace() {
                i += 1;
                continue;
            }
            let start = i;
            while i < to && !shape[i].is_ascii_whitespace() {
                i += 1;
            }
            tokens.push((start, i));
        }
        let mut stage = Stage {
            program: None,
            name: String::new(),
            words: Vec::new(),
            assignments: Vec::new(),
            output_targets: Vec::new(),
            from,
            to,
        };
        let mut tokens = tokens.into_iter();
        while let Some((a, b)) = tokens.next() {
            let shaped = std::str::from_utf8(&shape[a..b]).unwrap_or_default();
            let digits = shaped.trim_start_matches(|c: char| c.is_ascii_digit());
            let operator = digits.len() - digits.trim_start_matches(['<', '>', '&', '|']).len();
            if operator > 0 {
                let op = &digits[..operator];
                let target = if digits.len() > operator {
                    Some((a + (shaped.len() - digits.len()) + operator, b))
                } else {
                    tokens.next()
                };
                // `>&2` copies a descriptor, `>&file` writes the file: the target tells.
                if op.contains('>') {
                    stage.output_targets.extend(target);
                } else if let Some(target) = target {
                    stage.words.push(target);
                }
                continue;
            }
            let word = &line.text[a..b];
            if stage.program.is_none() {
                if let Some((name, _)) = word.split_once('=').filter(|(name, _)| {
                    !name.is_empty()
                        && name
                            .trim_end_matches('+')
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_')
                }) {
                    stage
                        .assignments
                        .push((name.trim_end_matches('+').to_string(), (a, b)));
                    continue;
                }
                if OPENERS.contains(&word) {
                    continue;
                }
                stage.program = Some((a, b));
                stage.name = word.trim_matches(['"', '\'']).to_string();
                continue;
            }
            stage.words.push((a, b));
        }
        stage
    }

    /// Whether the program only reads what it's given and runs none of it: awk and sed without a
    /// program file, and with no command that runs or writes in their script.
    pub(super) fn reads_only(&self, line: &Line) -> bool {
        let Some(name) = (self
            .name
            .strip_prefix("/usr/bin/")
            .or(self.name.strip_prefix("/bin/")))
        .or(Some(self.name.as_str()))
        .filter(|name| READ_ONLY.contains(name)) else {
            // A stage with no program (`> file`, assignments alone) runs nothing.
            return self.program.is_none();
        };
        let script: String = (self.from..self.to)
            .filter(|&i| line.shape[i] == b'q')
            .map(|i| line.text.as_bytes()[i] as char)
            .collect();
        let file_option = (self.words.iter())
            .map(|&(a, b)| &line.text[a..b])
            .any(|word| word.starts_with("-f") || word.starts_with("--file"));
        match name {
            "awk" | "gawk" | "mawk" | "nawk" => {
                !file_option
                    && !script.contains("system")
                    && !script.contains("getline")
                    && !script.contains('>')
                    && !script.replace("||", "").contains('|')
            }
            "sed" | "gsed" => {
                static RUNS: once_cell::sync::Lazy<regex::Regex> =
                    once_cell::sync::Lazy::new(|| {
                        regex::Regex::new(r"(?:^|[;{}\n/])\s*[ewW](?:\s|$|;|\})")
                            .expect("a valid regex")
                    });
                !file_option && !RUNS.is_match(&script)
            }
            _ => true,
        }
    }
}
