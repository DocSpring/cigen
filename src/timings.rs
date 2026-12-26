//! `CIGEN_TIMINGS=1`: how long each phase of a command takes, on stderr, for profiling (#950).

use std::time::Instant;

/// Runs `run`, and with `CIGEN_TIMINGS` set, prints how long it took under `label`.
pub fn time<T>(label: &str, run: impl FnOnce() -> T) -> T {
    if std::env::var_os("CIGEN_TIMINGS").is_none() {
        return run();
    }
    let start = Instant::now();
    let out = run();
    eprintln!("timing {label}: {} ms", start.elapsed().as_millis());
    out
}
