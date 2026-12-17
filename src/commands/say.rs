//! Progress lines a command prints on stdout, which `cigen replay` turns off while it runs the
//! setup job's commands in its own process: its report is on stdout too.

use std::cell::Cell;

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// Whether this thread's commands print their progress lines.
pub(crate) fn quiet() -> bool {
    QUIET.with(Cell::get)
}

/// Runs `f` with this thread's progress lines off.
pub(crate) fn quietly<T>(f: impl FnOnce() -> T) -> T {
    let before = QUIET.with(|quiet| quiet.replace(true));
    let out = f();
    QUIET.with(|quiet| quiet.set(before));
    out
}

/// `println!`, unless this thread is [`quietly`] running a command for `cigen replay`.
macro_rules! say {
    ($($arg:tt)*) => {
        if !$crate::commands::say::quiet() {
            println!($($arg)*);
        }
    };
}
