//! Vouched steps (#431): a `run:` step with `vouch: "<reason>"`. When the strict grammar refuses
//! its script, the refusal becomes a note ([`Vouched::refused`]) instead of a reason the job
//! always runs. Nothing else changes for the step: the files it names are looked up as before,
//! from where it starts, and the globs among its words are hashed as patterns, since the grammar
//! never read which of them decide what it does. What stays a reason to run:
//!
//! - a vouched step cigen can't read whose text may change directory (`cd`, `pushd`, `eval`,
//!   `source`, a command word built by expansion; `paths::may_change_directory`): cigen must know
//!   where it looks its files up;
//! - a vouched step cigen can't read whose text may write settings a later step reads without
//!   naming them (`git config`, `.git/`, `core.hooksPath`, `.npmrc`, `npm config`, `.cargo/`;
//!   `paths::writes_settings`), matched on the raw text;
//! - everything the walk finds that isn't the grammar's refusal: a directory it can't place, a
//!   backslash path, a symbolic link out of the project;
//! - the steps after it: cigen didn't see what the rest of the vouched step wrote, so they're
//!   read as if it may have written any path outside the project, and, when its text names a
//!   file that sets their environment, are refused (`paths::strict::vouched`). Steps are read
//!   the job's own first, then each command's in name order, not in the order they run, so when
//!   a command's vouched step cigen couldn't read, every step of the job, its own and every
//!   command's, is read again as a step after it (`Walk::job`).
//!
//! The reason and the step's text are in the job's own definition, which is hashed.

use super::Walk;
use crate::inputs::paths::{Move, changes_later_steps, may_change_directory, writes_settings};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// A step the config vouches for, and what the grammar refused in it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Vouched {
    /// The step, by its `name`, or else its script's first line, in backticks
    pub step: String,
    /// The reason the config gives
    pub reason: String,
    /// What the grammar refused in it, now notes: empty when cigen reads all of it
    pub refused: BTreeSet<String>,
    /// What the grammar refused in it that the vouch can't cover (it may change directory), so
    /// the job still always runs
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub kept: BTreeSet<String>,
}

/// Longest first line shown for a step with no name.
const LONGEST: usize = 60;

impl Walk<'_> {
    /// Starts reading the step `map`: when it holds a reason in `vouch`, notes it and returns
    /// what was being vouched for before (a step inside another), to put back after it.
    pub(super) fn enter_vouched(&mut self, map: &Map<String, Value>) -> Option<Option<usize>> {
        let Some(Value::String(reason)) =
            (map.get("vouch")).filter(|_| self.depth == 0 && map.contains_key("run"))
        else {
            return None;
        };
        let step = match &self.command {
            Some(command) => format!("{} in command `{command}`", label(map)),
            None => label(map),
        };
        let entry = Vouched {
            step,
            reason: reason.clone(),
            refused: BTreeSet::new(),
            kept: BTreeSet::new(),
        };
        let index = match self
            .vouched
            .iter()
            .position(|known| known.step == entry.step && known.reason == entry.reason)
        {
            Some(index) => index,
            None => {
                self.vouched.push(entry);
                self.vouched.len() - 1
            }
        };
        Some(self.vouch.replace(index))
    }

    /// The moves of a script the grammar read as `moves`: in a vouched step, a refusal becomes a
    /// note and the step is taken not to move, unless its text may change directory. Returns
    /// the moves, and whether a refusal became a note.
    pub(super) fn vouched_moves(
        &mut self,
        moves: Vec<Move>,
        text: &str,
        normalized: &str,
    ) -> (Vec<Move>, bool) {
        let Some(index) = self.vouch else {
            return (moves, false);
        };
        let [Move::Unreadable(why)] = moves.as_slice() else {
            return (moves, false);
        };
        let kept = match (
            may_change_directory(normalized, false),
            writes_settings(text),
        ) {
            (Some(moving), _) => Some(format!(
                "{why}, in a vouched step whose text has {moving}: a vouch can't cover a step that may change \
                 directory"
            )),
            (None, Some(setting)) => Some(format!(
                "{why}, in a vouched step whose text names {setting}: a vouch can't cover a step that may \
                 write settings a later step reads"
            )),
            (None, None) => None,
        };
        if let Some(why) = kept {
            if !self.rereading {
                self.vouched[index].kept.insert(why.clone());
            }
            return (vec![Move::Unreadable(why)], false);
        }
        // Read again after a command's unread vouched step (`Walk::job`), the refusal is one
        // of the steps after it, noted only if the first reading noted nothing.
        if !self.rereading || self.vouched[index].refused.is_empty() {
            self.vouched[index].refused.insert(why.clone());
        }
        let mut outside = self.outside_written.borrow_mut();
        outside.unknown = true;
        let env = changes_later_steps(text);
        outside.unknown_env |= env;
        if self.command.is_some() {
            self.command_unread = Some(self.command_unread.unwrap_or(false) || env);
        }
        (vec![Move::End], true)
    }
}

/// A step's label: its `name` (on the step or inside `run:`), else its script's first line.
fn label(map: &Map<String, Value>) -> String {
    let inner = map.get("run").and_then(Value::as_object);
    let name = (map.get("name"))
        .or_else(|| inner.and_then(|run| run.get("name")))
        .and_then(Value::as_str);
    if let Some(name) = name {
        return format!("`{name}`");
    }
    let script = (map.get("run").and_then(Value::as_str))
        .or_else(|| inner.and_then(|run| run.get("command")?.as_str()))
        .unwrap_or_default();
    let line = script.lines().find(|line| !line.trim().is_empty());
    let line: String = line
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match line.char_indices().nth(LONGEST) {
        Some((at, _)) => format!("`{}…`", &line[..at]),
        None => format!("`{line}`"),
    }
}

/// The words of an unread vouched step that look like globs of project paths (`tools/*.sh`):
/// the grammar didn't read which of them decide what the step does, so each is hashed as a
/// pattern of tracked files, as a `compgen -G` glob is.
pub(super) fn globs(tokens: &[String]) -> BTreeSet<String> {
    tokens
        .iter()
        .map(|token| token.trim_start_matches("./"))
        .filter(|token| {
            token.contains(['*', '?'])
                && !token.starts_with(['/', '-'])
                && token
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_./*?-".contains(c))
                && !token.split('/').any(|part| part == "..")
        })
        .map(str::to_string)
        .collect()
}
