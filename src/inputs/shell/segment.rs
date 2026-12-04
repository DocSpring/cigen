//! One segment of a line (a simple command), and whether it always runs: a `cd` after `&&`
//! following another command, after `||`, or inside `if`, a loop or `case` may not happen.
use super::Reader;
use super::syntax::{Segment, is_assignment, is_redirect_operator, words};
use super::words::names_a_command;
use super::words::{KEYWORDS_BEFORE_A_COMMAND, KEYWORDS_WITHOUT_A_COMMAND, PREFIXES};

/// Words that open a construct whose body may not run, and those that close one.
const OPENERS: &[&str] = &["case", "for", "if", "select", "until", "while"];
const CLOSERS: &[&str] = &["done", "esac", "fi"];

/// Where the reader is in the text's control flow.
#[derive(Default)]
pub(super) struct Flow {
    /// How many `if`s, loops and `case`s it's inside.
    depth: i32,
    /// Whether the rest of this and-or list may not run at all (after `||`).
    after_or: bool,
    /// Whether the rest of this list runs only if earlier commands passed (`&&` after a
    /// command other than `cd`): a `cd` here holds for the list, but not after it.
    after_and: bool,
    /// Whether this and-or list has run a command other than `cd`.
    ran_other: bool,
    /// Whether this list ran a `cd` that only holds for the list.
    cd_in_list: bool,
    /// Whether the last line ended in `&&`, `||` or `|`, so this one carries on its list.
    pub continues: bool,
}

impl Flow {
    /// Starts a line. Returns whether the directory is no longer known: the list that ended
    /// ran a `cd` that might not have happened.
    pub fn new_line(&mut self) -> bool {
        if self.continues {
            false
        } else {
            self.end_list()
        }
    }

    /// Ends an and-or list; whether the directory is no longer known.
    pub fn end_list(&mut self) -> bool {
        let forget = self.cd_in_list;
        self.after_or = false;
        self.after_and = false;
        self.ran_other = false;
        self.cd_in_list = false;
        forget
    }

    /// Reads where `segment` starts. Returns whether a `cd` in it may not happen at all, and
    /// whether the directory is no longer known (a list ended).
    pub fn before(&mut self, segment: &Segment) -> (bool, bool) {
        let before = segment.before.as_str();
        let mut forget = false;
        if before.contains("||") {
            self.after_or = true;
        } else if before.contains("&&") {
            self.after_and |= self.ran_other;
        } else if !before.is_empty() {
            forget = self.end_list();
        }
        for word in words(&segment.text) {
            if OPENERS.contains(&word.as_str()) {
                self.depth += 1;
            } else if !KEYWORDS_BEFORE_A_COMMAND.contains(&word.as_str()) {
                break;
            }
        }
        (self.depth > 0 || self.after_or, forget)
    }

    pub fn after(&mut self, segment: &str) {
        let command = words(segment).into_iter().find(|word| {
            !OPENERS.contains(&word.as_str()) && !KEYWORDS_BEFORE_A_COMMAND.contains(&word.as_str())
        });
        match command.as_deref() {
            Some(word) if CLOSERS.contains(&word) => self.depth = (self.depth - 1).max(0),
            Some("cd") => self.cd_in_list |= self.after_and,
            _ => self.ran_other = true,
        }
    }
}

/// A CircleCI parameter (`<< parameters.cmd >>`), quoted so it reads as one word.
fn is_template(word: &str) -> bool {
    word.starts_with("<<") && word[2..].contains(">>")
}

impl Reader<'_> {
    pub(super) fn segment(&mut self, segment: &str, origin: &str) {
        let words = words(segment);
        let mut index = 0;
        while index < words.len() {
            let word = words[index].as_str();
            if is_assignment(word) {
                let name = word.split_once('=').map_or(word, |(name, _)| name);
                if names_a_command(name) {
                    return self.opaque(format!(
                        "`{name}` in {origin}, which names a command another program runs"
                    ));
                }
                index += 1;
            } else if KEYWORDS_BEFORE_A_COMMAND.contains(&word) {
                index += 1;
            } else if is_redirect_operator(word) {
                index += 2;
            } else if (word.starts_with('<') || word.starts_with('>')) && !is_template(word) {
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
}
