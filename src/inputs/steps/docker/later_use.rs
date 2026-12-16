//! A pull or tag by a reference cigen can't see (#806), then anything in the job that may run an
//! image. The pulled image is an input of that run which the job's hash doesn't cover, so the job
//! always runs (refused under strict reading). A pull alone, or one followed only by pushes,
//! tags and inspections, changes nothing a step runs.
//!
//! The check doesn't trust the shell grammar to find every later run (`make test`, `sh
//! ci/run.sh`): after an unseen pull, a later command in the same script counts when any of its
//! words names a container tool, and a later step counts when its raw text does, or a file it runs
//! reaches one that does (`env_files::scan`, looking for [`names_containers`]).

use super::moving::{Moving, moving_in};
use super::runs::{commands, is_literal};
use crate::inputs::steps::Walk;
use crate::inputs::steps::env_files::names_containers;

impl Walk<'_> {
    /// Reads a script's commands (`own`, then the `$( )` and `sh -c` text in it, `inner`, which
    /// runs somewhere in it) for an unseen pull and a later use.
    pub(super) fn later_uses(&mut self, own: &[String], inner: &[String]) {
        let inner = commands(inner);
        // A pull inside `$( )` may run before any of the script's own commands.
        if self.unseen_pull.is_none() {
            self.unseen_pull = inner.iter().find_map(|(_, words, _)| unseen_move(words));
        }
        for (_, words, _) in commands(own).iter().chain(&inner) {
            if let Some(pull) = &self.unseen_pull
                && uses(words)
            {
                self.unplaced.insert(use_after(pull, &words.join(" ")));
            }
            if self.unseen_pull.is_none() {
                self.unseen_pull = unseen_move(words);
            }
        }
    }

    /// A step after an unseen pull whose raw text, as written in the config, names a container
    /// tool (`step`, as JSON).
    pub(in crate::inputs::steps) fn later_step(&mut self, step: &str) {
        if let Some(pull) = &self.unseen_pull
            && names_containers(step)
        {
            self.unplaced
                .insert(use_after(pull, "a later step that names a container tool"));
        }
    }

    /// A step after an unseen pull that runs a file reaching one that names a container tool.
    pub(in crate::inputs::steps) fn later_files(&mut self, found: bool) {
        if let Some(pull) = &self.unseen_pull
            && found
        {
            self.unplaced.insert(use_after(
                pull,
                "a file the step runs, which names a container tool",
            ));
        }
    }
}

/// The refusal for `later`, after the unseen `pull`.
fn use_after(pull: &str, later: &str) -> String {
    format!(
        "`{pull}`, an image pulled by a reference cigen can't see, then `{later}`, which may run it"
    )
}

/// The command `words`, when it pulls or tags an image by a reference cigen can't see: one that
/// changes what a later run may start without the hash seeing it.
fn unseen_move(words: &[&str]) -> Option<String> {
    let (what, references) = moving_in(words)?;
    let changes = matches!(what, Moving::Pull | Moving::Tag);
    (changes && references.iter().any(|reference| !is_literal(reference))).then(|| words.join(" "))
}

/// Whether the command `words` may run an image: any command but a moving one with a word that
/// names a container tool.
fn uses(words: &[&str]) -> bool {
    moving_in(words).is_none() && words.iter().any(|word| names_containers(word))
}
