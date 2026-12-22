//! Warnings as data. A command run with `--format json` collects them, each with a stable code,
//! to print with its result; otherwise each goes to stderr as it happens, as text.

use serde::Serialize;
use std::fmt::Display;
use std::sync::Mutex;

/// One warning: a stable code (a provider's own diagnostic code) and what it says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    pub code: String,
    pub message: String,
}

/// The warnings collected so far, when collecting.
static COLLECTED: Mutex<Option<Vec<Warning>>> = Mutex::new(None);

/// From now on, collect warnings instead of printing them.
pub fn collect_warnings() {
    *COLLECTED.lock().expect("the warnings lock") = Some(Vec::new());
}

/// Whether warnings are being collected: a command is printing JSON.
pub fn collecting() -> bool {
    COLLECTED.lock().expect("the warnings lock").is_some()
}

/// The warnings collected so far, emptied.
pub fn take_warnings() -> Vec<Warning> {
    COLLECTED
        .lock()
        .expect("the warnings lock")
        .as_mut()
        .map(std::mem::take)
        .unwrap_or_default()
}

/// Whether warnings are left out ([`skip_warnings`]).
static SKIPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From now on, leave warnings out, neither printed nor collected: `generate --check --fast`
/// says it gave none, and `validate` gives them all (#950).
pub fn skip_warnings() {
    SKIPPED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether warnings are left out, so work done only to give one can be left out too.
pub fn skipping_warnings() -> bool {
    SKIPPED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Set by `validate`, which lists every job that never skips for a reason the config can change
/// (`hashing::never_skips`), with that reason: converting the config then leaves out its own
/// note on such a job, so `validate` says it once (#614).
static NEVER_SKIPS_LISTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// From now on, the command lists the jobs that never skip itself.
pub fn list_never_skips() {
    NEVER_SKIPS_LISTED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the command lists the jobs that never skip itself.
pub fn never_skips_listed() -> bool {
    NEVER_SKIPS_LISTED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Reports a warning: collected with its code, or printed to stderr as `text`.
pub fn warn(code: &str, message: impl Into<String>, text: impl Display) {
    if skipping_warnings() {
        return;
    }
    let mut collected = COLLECTED.lock().expect("the warnings lock");
    match collected.as_mut() {
        Some(warnings) => warnings.push(Warning {
            code: code.to_string(),
            message: message.into(),
        }),
        None => line(text),
    }
}

/// Prints `text` and a newline to stderr in one write. `eprintln!` writes a formatted line in
/// pieces, and a provider plugin shares cigen's stderr, so its log lines could land inside one.
pub fn line(text: impl Display) {
    use std::io::Write;
    let line = format!("{text}\n");
    // A failed write to stderr has nowhere to be reported.
    let _ = std::io::stderr().lock().write_all(line.as_bytes());
}

/// The lines [`once`] printed so far.
static PRINTED: Mutex<std::collections::BTreeSet<String>> =
    Mutex::new(std::collections::BTreeSet::new());

/// Prints `text` like [`line`], unless this process printed it already: a config is converted
/// more than once in one command (validating, then generating), and each note says it once.
pub fn once(text: impl Display) {
    let text = text.to_string();
    if PRINTED
        .lock()
        .expect("the printed lock")
        .insert(text.clone())
    {
        line(text);
    }
}
