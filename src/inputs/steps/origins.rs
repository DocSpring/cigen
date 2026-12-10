//! Where each refusal comes from, and what becomes of it (`crate::inputs::trust`).
//!
//! Every step and job key is read as an origin ([`Walk::as_origin`]): what it refuses is
//! collected apart from the rest, then handled by the job's policy. A trusted origin's refusals
//! are notes, and what it leaves for later steps is dropped: later steps are read as if it were
//! read and found clean. A refusal under `strict_inputs` makes the job run every time; one with
//! `strict_inputs: false` is set aside.
//!
//! A step refused only for what an earlier step left behind (a write cigen can't name, a file
//! that writes `$GITHUB_ENV`, git hooks) is blamed on that earlier step, where `trust_inputs`
//! goes (#595).

use super::Walk;
use crate::inputs::paths::{EarlierStep, after_earlier_step};
use crate::inputs::trust::{Fix, Handling, Origin, Refusal};
use anyhow::Result;

/// The steps that first left what refuses later steps.
#[derive(Default)]
pub(super) struct Writers {
    /// The step that wrote a file cigen can't name, and the line of that write
    unnamed: Option<(Origin, Option<String>)>,
    /// The step that named a file that writes an environment file
    env_file: Option<Origin>,
    /// The step that may have installed git hooks
    hooks: Option<Origin>,
}

impl Walk<'_> {
    /// Reads `origin` with `read`, then handles what it refused.
    pub(super) fn as_origin<T>(
        &mut self,
        origin: Origin,
        read: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let outer = std::mem::take(&mut self.unplaced);
        let outer_origin = self.origin.replace(origin.clone());
        let before = self.outside_written.borrow().clone();
        let result = read(self);
        let refused = std::mem::replace(&mut self.unplaced, outer);
        self.origin = outer_origin;
        if origin.trusted.is_some() {
            // What it leaves behind is the trust's to cover: later steps are read without it.
            *self.outside_written.borrow_mut() = before;
            self.trusted.insert(origin.clone());
        } else {
            self.note_writer(&origin, &before);
        }
        for why in refused {
            self.refuse(&origin, why);
        }
        result
    }

    /// Whether a refusal in the step being read becomes a note rather than a reason the job
    /// runs: it's trusted, or the job isn't strict. Its script is then read as if it didn't move.
    pub(super) fn lenient(&self) -> bool {
        self.origin
            .as_ref()
            .is_some_and(|origin| self.policy.handling(origin) != Handling::Refused)
    }

    /// Notes `origin` as the step that left a write cigen can't name, an environment file or
    /// git hooks for later steps, when it's the first to.
    fn note_writer(&mut self, origin: &Origin, before: &crate::inputs::paths::Carried) {
        let after = self.outside_written.borrow();
        if after.unnamed && !before.unnamed && self.writers.unnamed.is_none() {
            self.writers.unnamed = Some((origin.clone(), after.unnamed_line.clone()));
        }
        if after.env_file && !before.env_file && self.writers.env_file.is_none() {
            self.writers.env_file = Some(origin.clone());
        }
        if after.hooks && !before.hooks && self.writers.hooks.is_none() {
            self.writers.hooks = Some(origin.clone());
        }
    }

    /// Records `why`, refused in `origin`, and what becomes of it: under `strict_inputs` with no
    /// trust it makes the job run every time.
    fn refuse(&mut self, origin: &Origin, why: String) {
        let (origin, why) = self.blamed(origin, why);
        let handling = self.policy.handling(&origin);
        if handling == Handling::Refused {
            self.unplaced.insert(why.clone());
        }
        self.refusals.push(Refusal {
            origin,
            why,
            handling,
        });
    }

    /// The origin to blame for `why`, refused in `origin`: the earlier step that left what
    /// refuses it, when it's one that can hold `trust_inputs` and `origin` isn't trusted itself, else
    /// `origin`.
    fn blamed(&self, origin: &Origin, why: String) -> (Origin, String) {
        if origin.trusted.is_some() {
            return (origin.clone(), why);
        }
        let writer = match after_earlier_step(&why) {
            Some(EarlierStep::Unnamed) => self.writers.unnamed.as_ref().map(|(writer, line)| {
                let quoted = line
                    .as_ref()
                    .map(|line| format!(" (`{line}`)"))
                    .unwrap_or_default();
                (writer, format!("it writes a file cigen can't name{quoted}"))
            }),
            Some(EarlierStep::EnvFile) => (self.writers.env_file.as_ref()).map(|writer| {
                (
                    writer,
                    "it runs a file that writes `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV`"
                        .to_string(),
                )
            }),
            Some(EarlierStep::Hooks) => (self.writers.hooks.as_ref())
                .map(|writer| (writer, "it may install git hooks".to_string())),
            None => None,
        };
        match writer {
            Some((writer, what)) if writer.fix == Fix::Step && writer != origin => (
                writer.clone(),
                format!(
                    "{what}{}{} holds {why}",
                    crate::inputs::trust::report::LATER,
                    origin.label
                ),
            ),
            _ => (origin.clone(), why),
        }
    }
}
