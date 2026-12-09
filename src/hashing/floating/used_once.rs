//! Values used once: a floating pin cigen couldn't resolve hashes as something no other run
//! does, so no pass matches it and the job runs.

use super::Resolution;

thread_local! {
    static USED_ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many values used once this thread has resolved, so a hasher can tell which pins
    /// got one.
    static USED_ONCE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many values used once this thread has resolved so far.
pub fn used_once_count() -> usize {
    USED_ONCE_COUNT.with(std::cell::Cell::get)
}

/// Whether anything hashed on this thread so far, a needed job's pins included, got a value
/// used once: a hash that holds one matches no other, the planner's included.
pub fn hashed_a_value_used_once() -> bool {
    USED_ONCE.with(std::cell::Cell::get)
}

/// A value no other run hashes, so no pass matches it and the job runs.
pub(in crate::hashing) fn unresolved(name: &str, error: &str) -> Resolution {
    USED_ONCE.with(|used| used.set(true));
    USED_ONCE_COUNT.with(|count| count.set(count.get() + 1));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    Resolution {
        value: format!("unresolved {} {nanos}", std::process::id()),
        described: format!(
            "{name}, which couldn't be resolved ({error}), so this hash is used once and the job \
             runs"
        ),
        release: None,
    }
}
