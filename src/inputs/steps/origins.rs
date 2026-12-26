//! Where each refusal comes from, and what becomes of it (`crate::inputs::trust`).
//!
//! Every step and job key is read as an origin ([`Walk::as_origin`]): what it refuses is
//! collected apart from the rest, then handled by the job's policy. A trusted origin's refusals
//! are notes, and what it leaves for later steps that cigen can't follow (a write it can't name,
//! an environment file, git hooks) is dropped; what it follows (named writes, links) is carried. A refusal under `strict_inputs` makes the job run every time; one with
//! `strict_inputs: false` is set aside.
//!
//! A step refused only for what earlier steps left behind (a write cigen can't name, a file that
//! writes `$GITHUB_ENV`, git hooks) is blamed on every one of them, where `trust_inputs` goes
//! (#595). A trusted one is covered when a later step would have been refused for it
//! (`probe`), so the trust the error asked for is never "unneeded".

use super::Walk;
use crate::inputs::paths::{EarlierStep, Left, after_earlier_step};
use crate::inputs::trust::{Fix, Handling, Origin, Refusal};
use anyhow::Result;

/// A step that left what refuses later steps, and what it left.
pub(super) struct Writer {
    pub origin: Origin,
    pub left: Left,
}

impl Writer {
    /// Whether it left what `kind` is refused for. A write cigen can't name and an environment
    /// file refuse the same later commands, so each counts for both.
    fn leaves(&self, kind: EarlierStep) -> bool {
        match kind {
            EarlierStep::Unnamed | EarlierStep::EnvFile => self.left.unnamed || self.left.env_file,
            EarlierStep::Hooks => self.left.hooks,
        }
    }

    /// What it left, as an error says it.
    fn what(&self, kind: EarlierStep) -> String {
        let mut parts = Vec::new();
        if kind != EarlierStep::Hooks && self.left.unnamed {
            let quoted = (self.left.unnamed_line.as_ref())
                .map(|line| format!(" (`{line}`)"))
                .unwrap_or_default();
            parts.push(format!("it writes a file cigen can't name{quoted}"));
        }
        if kind != EarlierStep::Hooks && self.left.env_file {
            // Which file, and how the step reaches it (#658).
            let trail = (self.left.env_file_trail.as_ref())
                .map(|trail| format!(" ({trail})"))
                .unwrap_or_default();
            parts.push(format!(
                "it runs a file that writes `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV`{trail}"
            ));
        }
        if kind == EarlierStep::Hooks {
            parts.push("it may install git hooks".to_string());
        }
        parts.join(", and ")
    }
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
        let outer_left = std::mem::take(&mut self.outside_written.borrow_mut().left);
        let before = self.outside_written.borrow().clone();
        let result = read(self);
        let refused = std::mem::replace(&mut self.unplaced, outer);
        self.origin = outer_origin;
        let left = std::mem::take(&mut self.outside_written.borrow_mut().left);
        if left.unnamed || left.env_file || left.hooks {
            self.writers.push(Writer {
                origin: origin.clone(),
                left: left.clone(),
            });
        }
        if origin.trusted.is_some() {
            // What it leaves that cigen can't follow is the trust's to cover: later steps are read
            // without it. What cigen follows (files written by name, links made, directories
            // restored) is carried as from any step, so a later step that runs one is refused.
            let mut carried = self.outside_written.borrow_mut();
            carried.unnamed = before.unnamed;
            carried.unnamed_line = before.unnamed_line;
            carried.env_file = before.env_file;
            carried.hooks = before.hooks;
            // `opaque` (a project write cigen can't tell, #602) is carried: no step records it as
            // a writer, so the later step that prints such text holds the refusal and its trust.
            drop(carried);
            self.trusted.insert(origin.clone());
        }
        self.outside_written.borrow_mut().left = outer_left.merged(&left);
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

    /// Notes that the step being read may install git hooks for later steps.
    pub(super) fn installs_hooks(&self) {
        let mut carried = self.outside_written.borrow_mut();
        carried.hooks = true;
        carried.left.hooks = true;
    }

    /// The trusted steps that left something, as one leaves it all: what a later step is read
    /// with to tell whether it needed them (`probe`).
    pub(super) fn trusted_left(&self) -> Option<Left> {
        (self.writers.iter())
            .filter(|writer| writer.origin.trusted.is_some())
            .map(|writer| writer.left.clone())
            .reduce(|all, left| all.merged(&left))
    }

    /// Records that the step being read would have been refused for `why` after what trusted
    /// steps left: each such step is covered by its trust.
    pub(super) fn needed_trusted(&mut self, why: &str) {
        if let Some(kind) = after_earlier_step(why) {
            self.needed_trusted_for(kind, why);
        }
    }

    /// [`Walk::needed_trusted`] for a refusal for what earlier steps left of `kind`.
    pub(super) fn needed_trusted_for(&mut self, kind: EarlierStep, why: &str) {
        let label = self
            .origin
            .as_ref()
            .map(|origin| origin.label.clone())
            .unwrap_or_default();
        let covered: Vec<Refusal> = (self.writers.iter())
            .filter(|writer| writer.origin.trusted.is_some() && writer.leaves(kind))
            .map(|writer| Refusal {
                origin: writer.origin.clone(),
                why: later(&writer.what(kind), &label, why),
                handling: Handling::Trusted,
            })
            .collect();
        self.refusals.extend(covered);
    }

    /// Records `why`, refused in `origin`, and what becomes of it: under `strict_inputs` with no
    /// trust it makes the job run every time.
    fn refuse(&mut self, origin: &Origin, why: String) {
        for (origin, why) in self.blamed(origin, why) {
            let handling = self.policy.handling_of(&origin, &why);
            if handling.always_runs() {
                self.unplaced.insert(why.clone());
            }
            self.refusals.push(Refusal {
                origin,
                why,
                handling,
            });
        }
    }

    /// The origins to blame for `why`, refused in `origin`: every earlier step that left what
    /// refuses it and can hold `trust_inputs`, when `origin` isn't trusted itself, else `origin`.
    fn blamed(&self, origin: &Origin, why: String) -> Vec<(Origin, String)> {
        let kind = after_earlier_step(&why).filter(|_| origin.trusted.is_none());
        let Some(kind) = kind else {
            return vec![(origin.clone(), why)];
        };
        let writers: Vec<(Origin, String)> = (self.writers.iter())
            .filter(|writer| writer.leaves(kind))
            .filter(|writer| writer.origin.fix == Fix::Step && writer.origin != *origin)
            .map(|writer| {
                (
                    writer.origin.clone(),
                    later(&writer.what(kind), &origin.label, &why),
                )
            })
            .collect();
        if writers.is_empty() {
            return vec![(origin.clone(), why)];
        }
        // A trusted writer's leftovers are dropped, so when every writer named is trusted what
        // refused the step came from somewhere none of them records: the step holds its own
        // refusal, and a trust never hides it (#626).
        let mut writers = writers;
        if writers.iter().all(|(writer, _)| writer.trusted.is_some()) {
            writers.push((origin.clone(), why));
        }
        writers
    }
}

/// The reason given to a writer that left `what` for the later step `label`, refused for `why`.
fn later(what: &str, label: &str, why: &str) -> String {
    format!(
        "{what}{}{label} holds {why}",
        crate::inputs::trust::report::LATER
    )
}
