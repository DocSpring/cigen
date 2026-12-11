//! How much memory an evaluation may use: two fixed numbers, like the tick budget, so a config
//! that fits fits on every machine.
//!
//! [`HEAP_LIMIT`] is starlark's own limit on its heap, which it checks between instructions: it
//! stops a config that grows a little at a time. One step can allocate far more before the next
//! check (`"x" * 1000000000` builds its whole string first), so [`Counted`], the binary's
//! allocator, holds the process under [`CEILING`]: an allocation that would pass it is refused
//! there, and the evaluator answers `failed` and exits instead of aborting.

use crate::eval;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const MIB: usize = 1 << 20;

/// Bytes starlark's heap may hold in one file's evaluation. A thousand jobs built by a helper
/// hold under 1 MiB (lib.rs's test), so this leaves over a hundred times that.
pub const HEAP_LIMIT: usize = 128 * MIB;

/// Bytes the evaluator process may hold at once, whatever holds them.
pub const CEILING: usize = 256 * MIB;

/// What starlark's heap limit error says. It has no useful span.
pub const HEAP_EXCEEDED: &str = "Heap memory limit of";

/// What an evaluation that ran out of memory says, either way.
pub fn exceeded() -> String {
    format!(
        "evaluation used more than its {} MiB of memory",
        HEAP_LIMIT / MIB
    )
}

pub fn suggestion() -> String {
    format!(
        "A file's evaluation may hold {} MiB, and no single step may take the evaluator past \
         {} MiB: look for a string or list repeated or built far beyond what the jobs need.",
        HEAP_LIMIT / MIB,
        CEILING / MIB
    )
}

/// The system allocator, counting what's held.
pub struct Counted;

/// Bytes held now
static HELD: AtomicUsize = AtomicUsize::new(0);
/// Set once an allocation has been refused: the failure is being reported, which allocates, and
/// then the process exits.
static REFUSED: AtomicBool = AtomicBool::new(false);

impl Counted {
    /// Counts `size` more bytes, or reports the evaluation over the ceiling and exits.
    fn take(size: usize) {
        let held = HELD.fetch_add(size, Ordering::Relaxed).saturating_add(size);
        if held > CEILING && !REFUSED.swap(true, Ordering::Relaxed) {
            let before = HELD.fetch_sub(size, Ordering::Relaxed) - size;
            refuse(before, size);
        }
    }

    fn give(size: usize) {
        HELD.fetch_sub(size, Ordering::Relaxed);
    }
}

// SAFETY: every call goes to `System` with the same arguments; the count is only bookkeeping.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::take(layout.size());
        // SAFETY: the caller's contract is `System`'s.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        Self::take(layout.size());
        // SAFETY: as `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as `alloc`.
        unsafe { System.dealloc(ptr, layout) };
        Self::give(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > layout.size() {
            Self::take(new_size - layout.size());
        }
        // SAFETY: as `alloc`.
        let moved = unsafe { System.realloc(ptr, layout, new_size) };
        if new_size < layout.size() {
            Self::give(layout.size() - new_size);
        }
        moved
    }
}

/// Answers `failed` and exits. Never unwinds: an allocator mustn't. Allocations from here on
/// aren't limited ([`REFUSED`]).
fn refuse(held: usize, size: usize) -> ! {
    eval::exit_with(
        format!(
            "evaluation ran out of memory: the evaluator held {} MiB and one step asked for {} MiB \
             more, which would pass the {} MiB it may hold",
            held.div_ceil(MIB),
            size.div_ceil(MIB),
            CEILING / MIB
        ),
        Some(suggestion()),
    )
}
