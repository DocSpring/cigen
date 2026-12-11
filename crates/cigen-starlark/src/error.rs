//! A Starlark failure as cigen reports it, at the `.star` file and line it happened.

use crate::eval::TICK_BUDGET;
use crate::memory;
use crate::protocol::Failure;
use std::fmt::Write;

pub fn failure(error: starlark::Error) -> Failure {
    let mut message = error.without_diagnostic().to_string();
    let stack = &error.call_stack().frames;
    if stack.len() > 1 {
        let _ = write!(message, "\nCalled from:");
        for frame in stack.iter().rev().skip(1) {
            if let Some(location) = &frame.location {
                let span = location.resolve_span();
                let _ = write!(
                    message,
                    "\n  {}:{} in {}",
                    location.filename(),
                    span.begin.line + 1,
                    frame.name
                );
            }
        }
    }
    let text = error.to_string();
    let suggestion = if text.contains(crate::eval::TICKS_EXCEEDED) {
        Some(format!(
            "A file's evaluation may take {TICK_BUDGET} ticks: look for a loop over a range much \
             larger than the jobs it builds."
        ))
    } else if text.contains(memory::HEAP_EXCEEDED) {
        Some(memory::suggestion())
    } else {
        None
    };
    let (file, line) = match error.span() {
        Some(span) => (
            Some(span.filename().to_string()),
            Some(span.resolve_span().begin.line + 1),
        ),
        None => (None, None),
    };
    Failure {
        file,
        line,
        message,
        suggestion,
    }
}
