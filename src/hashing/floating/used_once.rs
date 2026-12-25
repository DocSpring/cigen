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

/// How many values used once this process has made, on any thread.
static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A value used once, made at `nanos` past the epoch: the process id and the time tell runs
/// apart, and a count of the values this process made tells apart two made in the same clock
/// tick on different threads (`cigen replay` hashes commits on several at once, #1017).
fn value_at(nanos: u128) -> String {
    let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("unresolved {} {nanos} {made}", std::process::id())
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
        value: value_at(nanos),
        described: format!(
            "{name}, which couldn't be resolved ({error}), so this hash is used once and the job \
             runs"
        ),
        release: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two values made in the same clock tick differ (#1017).
    #[test]
    fn values_made_in_one_tick_differ() {
        assert_ne!(value_at(42), value_at(42));
    }

    /// Values made on many threads at once all differ.
    #[test]
    fn values_made_on_many_threads_at_once_differ() {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(32));
        let threads: Vec<_> = (0..32)
            .map(|_| {
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    (0..50)
                        .map(|_| unresolved("x", "y").value)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let values: Vec<String> = threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect();
        let distinct: std::collections::BTreeSet<&String> = values.iter().collect();
        assert_eq!(distinct.len(), values.len());
    }
}
