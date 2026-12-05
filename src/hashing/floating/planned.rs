//! Rust channels a planner resolved, handed to the job's hash step (`CIGEN_RUST_CHANNELS`), so
//! the job hashes the manifest its plan hashed without fetching it: only the plan needs to
//! reach the dist server, and a release between the plan and the job doesn't change the job's
//! hash. And the record of what each Rust channel resolved to while hashing, which the plan
//! hands on and `cigen check-toolchains` compares with the toolchain the job installed.
use super::Resolution;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

thread_local! {
    static PLANNED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static RESOLVED: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
    static SELF_RESOLVED: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with the checksums a planner resolved Rust channels to (channel → sha256).
pub fn with_planned_rust_channels<T>(
    channels: BTreeMap<String, String>,
    f: impl FnOnce() -> T,
) -> T {
    let previous = PLANNED.with(|current| current.replace(channels));
    let result = f();
    PLANNED.with(|current| current.replace(previous));
    result
}

/// Whether `value` is a sha256 in hex, as a channel's checksum is.
pub fn is_checksum(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The checksum the planner resolved `channel` to, if it passed one.
pub(super) fn planned(channel: &str) -> Option<String> {
    PLANNED.with(|current| current.borrow().get(channel).cloned())
}

/// Whether a planner passed any channels: a job that then fetches one itself may hash a
/// different manifest from its plan's, which isn't a bug.
pub(super) fn planning() -> bool {
    PLANNED.with(|current| !current.borrow().is_empty())
}

/// Notes what `channel` resolved to (a checksum), and whether the job fetched it itself.
pub(super) fn note(channel: &str, checksum: &str, fetched: bool) {
    RESOLVED.with(|resolved| {
        resolved
            .borrow_mut()
            .insert(channel.to_string(), checksum.to_string())
    });
    if fetched && planning() {
        SELF_RESOLVED.with(|flag| flag.set(true));
    }
}

/// Every Rust channel resolved on this thread since the last call, a needed job's included,
/// with its checksum; then forgets them.
pub fn take_resolved_rust_channels() -> BTreeMap<String, String> {
    RESOLVED.with(|resolved| std::mem::take(&mut *resolved.borrow_mut()))
}

/// Whether a job given planned channels resolved one itself (the planner passed none for it),
/// so its hash can differ from its plan's.
pub fn resolved_a_rust_channel_itself() -> bool {
    SELF_RESOLVED.with(Cell::get)
}

/// A Rust channel now: the checksum its plan resolved, or else the one it has on the dist server.
pub(super) fn live_rust(channel: &str) -> Resolution {
    if let Some(checksum) = planned(channel) {
        note(channel, &checksum, false);
        return Resolution {
            described: format!(
                "{}'s manifest as the plan resolved it (sha256 {})",
                super::rust::name(channel),
                &checksum[..12]
            ),
            value: checksum,
            release: None,
        };
    }
    if planning() {
        let message = format!(
            "the plan handed this job Rust channels, but not `{channel}`, so the job resolves it itself, and its hash can differ from the plan's"
        );
        crate::report::warn(
            "unplanned_rust_channel",
            message.clone(),
            format!("warning: {message}"),
        );
    }
    let resolution = super::rust::live(channel);
    if is_checksum(&resolution.value) {
        note(channel, &resolution.value, true);
    }
    resolution
}
