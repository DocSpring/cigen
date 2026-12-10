//! What a plan hands each job about its command inputs (`CIGEN_COMMAND_OUTPUTS`), so the job
//! hashes what the plan's run printed rather than running the command again: the output's
//! SHA-256 and length, the output itself only for an input with `name:` (the job's steps get it),
//! or why the plan's run failed. And the record of what each command resolved to while hashing,
//! which the plan hands on.

use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// What one command resolved to, as a plan hands it to a job.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handed {
    /// The SHA-256 of the output, in hex
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The output's length in bytes
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<usize>,
    /// The output itself, for an input with `name:`, whose job's steps get it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Why the plan's run gave no value: the job then runs, under a hash used once
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

thread_local! {
    static PLANNED: RefCell<BTreeMap<String, Handed>> = const { RefCell::new(BTreeMap::new()) };
    static RESOLVED: RefCell<BTreeMap<String, Handed>> = const { RefCell::new(BTreeMap::new()) };
    /// Whether a command ran here rather than its plan's output being used.
    static SELF_RESOLVED: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with what a plan handed the job about its commands ([`super::key`] → [`Handed`]).
pub fn with_planned_command_outputs<T>(
    outputs: BTreeMap<String, Handed>,
    f: impl FnOnce() -> T,
) -> T {
    let previous = PLANNED.with(|current| current.replace(outputs));
    let result = f();
    PLANNED.with(|current| current.replace(previous));
    result
}

/// What the plan handed for the command input with `key` ([`super::key`]), if anything.
pub(super) fn planned(key: &str) -> Option<Handed> {
    PLANNED.with(|current| current.borrow().get(key).cloned())
}

/// Whether a plan handed this job any command outputs.
pub(super) fn planning() -> bool {
    PLANNED.with(|current| !current.borrow().is_empty())
}

/// Notes what the command input with `key` resolved to. An output kept for one input with
/// `name:` stays, even if another input of the same command has none.
pub(super) fn note(key: &str, handed: Handed, ran_here: bool) {
    RESOLVED.with(|resolved| {
        let mut resolved = resolved.borrow_mut();
        let entry = resolved.entry(key.to_string()).or_default();
        let value = entry.value.take().or(handed.value.clone());
        *entry = Handed { value, ..handed };
    });
    if ran_here {
        SELF_RESOLVED.with(|flag| flag.set(true));
    }
}

/// Every command resolved on this thread since the last call, a needed job's included; then
/// forgets them.
pub fn take_resolved_command_outputs() -> BTreeMap<String, Handed> {
    RESOLVED.with(|resolved| std::mem::take(&mut *resolved.borrow_mut()))
}

/// Whether this thread ran a command itself rather than taking its plan's output, so the job's
/// hash can differ from the plan's.
pub fn ran_a_command_itself() -> bool {
    SELF_RESOLVED.with(Cell::get)
}
