//! Writers into a system file any text may go into (`system::any_content`: `/etc/hosts`, apt's
//! pin priorities), other than a redirection, `tee`, `dd` or a filter, which `written` checks
//! (#602's fifth review). What a download, a remote copy, a link or a copy from outside the
//! project leaves there differs between runs with the same hash, so each makes the job always
//! run (`Why::UnseenContent`). Only a `cp` or `install` of project files named literally, after
//! only commands whose writes cigen models, leaves it skipping, with each file checked as one
//! the job's hash reads (`Placed::Text`), as `cat ci/hosts | sudo tee -a /etc/hosts` is.

use super::carried::Placed;
use super::expansions::reads_without_running;
use super::lex::Word;
use super::{Parser, Refusal, programs, system};
use crate::inputs::paths::strict::why::Why;

/// Programs `written` reads the targets of, and ones that only look at a file they name.
const CHECKED_ELSEWHERE: &[&str] = &[
    "tee",
    "dd",
    "sort",
    "uniq",
    "ls",
    "stat",
    "file",
    "diff",
    "cmp",
    "md5sum",
    "sha256sum",
    "getent",
    "chmod",
    "chown",
    "less",
    "more",
];

/// Programs that copy, move or link the files they name into the last one, or `-t`'s.
const COPIES: &[&str] = &["cp", "mv", "install", "ln", "link", "rsync", "scp"];

impl Parser<'_> {
    /// Refuses `program` with `args` when it writes into a system file any text may go into
    /// content cigen can't see.
    pub(super) fn record_system_files(
        &mut self,
        program: &str,
        args: &[Word],
        at: usize,
    ) -> Result<(), Refusal> {
        if CHECKED_ELSEWHERE.contains(&program)
            || reads_without_running(program)
            || programs::is_shell(program)
        {
            return Ok(());
        }
        let operands: Vec<&Word> = operands(args);
        if COPIES.contains(&program) {
            let target = target_directory(program, args);
            let Some(destination) = target.or(operands.last().copied()) else {
                return Ok(());
            };
            if !self.names_system_file(destination) {
                return Ok(());
            }
            let sources: Vec<&Word> = (operands.iter().copied())
                .filter(|word| !std::ptr::eq(*word, destination))
                .collect();
            let seen = matches!(program, "cp" | "install")
                .then(|| self.project_files(&sources))
                .flatten();
            let Some(files) = seen else {
                return Err((Why::UnseenContent, at));
            };
            let here = self.moves.len();
            (self.climbs.get_mut())
                .extend(files.into_iter().map(|file| (here, Placed::Text(file))));
            return Ok(());
        }
        if args.iter().any(|word| self.names_system_file(word)) {
            return Err((Why::UnseenContent, at));
        }
        Ok(())
    }

    /// Whether `word` names a system file any text may go into, itself or as an option's value
    /// (`-o/etc/hosts`, `--output=/etc/hosts`).
    fn names_system_file(&self, word: &Word) -> bool {
        let text = word.text.trim_matches(['"', '\'']);
        let named = self.named(word, &word.text);
        named.as_deref().is_some_and(system::any_content)
            || holds_path(text, "/etc/hosts")
            || holds_path(text, "/etc/apt/preferences.d")
    }
}

/// Whether `text` holds `path` itself, in any value form (`-o/etc/hosts`, `--output="/etc/hosts"`),
/// not a longer name: `/etc/hosts.d/x` isn't `/etc/hosts` (#634's merge).
fn holds_path(text: &str, path: &str) -> bool {
    (text.match_indices(path)).any(|(at, _)| {
        let next = text[at + path.len()..].chars().next();
        next.is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
    })
}

/// Options of the copies whose value is the next word, not an operand (`install -m 644`).
const VALUES: &[&str] = &[
    "-m", "-o", "-g", "-S", "--mode", "--owner", "--group", "--suffix", "-e", "--rsh", "-P", "-i",
    "-F", "-l",
];

/// The words of `args` that aren't options or their values, and every word after `--`.
fn operands(args: &[Word]) -> Vec<&Word> {
    let mut found = Vec::new();
    let mut ended = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if !ended && word.text == "--" {
            ended = true;
        } else if !ended && VALUES.contains(&word.text.as_str()) {
            words.next();
        } else if ended || !word.text.starts_with('-') {
            found.push(word);
        }
    }
    found
}

/// The word naming GNU `cp`'s, `mv`'s, `ln`'s or `install`'s `-t` folder: rsync's and scp's `-t`
/// is another option.
fn target_directory<'a>(program: &str, args: &'a [Word]) -> Option<&'a Word> {
    if !matches!(program, "cp" | "mv" | "ln" | "install") {
        return None;
    }
    args.iter().enumerate().find_map(|(index, word)| {
        let text = word.text.as_str();
        let attached =
            text.starts_with("--target-directory=") || (text.starts_with("-t") && text.len() > 2);
        if text == "-t" || text == "--target-directory" {
            args.get(index + 1)
        } else {
            attached.then_some(word)
        }
    })
}
