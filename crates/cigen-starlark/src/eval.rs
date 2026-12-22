//! Running the entry files: each top-level `.star` file of the config, in the order cigen sends.
//!
//! Entries and the helpers they `load()` build config only through `cigen.job`, `cigen.command`,
//! `cigen.template`, `cigen.service` and `cigen.workflow`. Nothing reads back what's been
//! registered, so the order entries run in changes nothing. Recursion is bounded by the call stack,
//! loops by a tick budget and memory by [`memory`]'s limits, all fixed numbers, so the same commit
//! always builds the same config.

use crate::builtins::{self, Context, Registrations};
use crate::error;
use crate::loader::{At, Loader};
use crate::memory;
use crate::protocol::{Failure, Out, Registration};
use starlark::codemap::{FileSpan, FileSpanRef};
use starlark::environment::Module;
use starlark::eval::{BeforeStmtFunc, BeforeStmtFuncDyn, Evaluator};
use std::cell::{Cell, RefCell};
use std::io::Write;

/// Ticks (starlark's count of loop iterations and calls) one file's evaluation may take: a
/// fixed number, so a config that fits fits on every machine. A thousand jobs built by a helper
/// take about 9,000 (the test below), so this leaves a hundred times that.
pub const TICK_BUDGET: u64 = 1_000_000;

/// How deep calls may nest. Starlark has no `while`, and this bounds recursion.
const MAX_CALL_STACK: usize = 200;

/// What `entries` register, in order, and the ticks they took.
pub fn evaluate(loader: &Loader, entries: &[String]) -> Result<(Vec<Registration>, u64), Failure> {
    let mut all = Vec::new();
    let mut ticks = 0;
    for entry in entries {
        let registrations = Registrations::default();
        ticks += run(loader, entry, &registrations)?;
        all.extend(registrations.take());
    }
    Ok((all, ticks))
}

fn run(loader: &Loader, entry: &str, registrations: &Registrations) -> Result<u64, Failure> {
    POSITION.with_borrow_mut(|position| {
        *position = Position {
            entry: Some(entry.to_string()),
            ..Position::default()
        }
    });
    run_entry(loader, entry, registrations).map_err(|mut failure| {
        let spot = spot();
        let failed_in = loader.failed_in();
        let heap = failure.message.contains(memory::HEAP_EXCEEDED);
        if heap {
            // starlark's says its span may be wrong; the place is the statement's, as below.
            failure.message = memory::exceeded();
        }
        // The limits' errors have no span: it's where the last statement ran, in the function
        // that ran it, which may be a helper's called from the entry.
        let limit = heap || failure.message.contains(TICKS_EXCEEDED);
        if let Some(spot) = spot.filter(|_| limit) {
            if let Some(function) = &spot.function {
                failure.message.push_str(&format!(", in `{function}`"));
            }
            failure.file = Some(spot.file);
            failure.line = Some(spot.line);
        // A helper's error is the helper's, not the `load()` that passed it on. One without a
        // span belongs to the file being evaluated.
        } else if let Some((file, line)) = failed_in {
            failure.file = Some(file);
            failure.line = line;
        } else if failure.file.is_none() {
            failure.file = Some(entry.to_string());
        }
        failure
    })
}

fn run_entry(loader: &Loader, entry: &str, registrations: &Registrations) -> Result<u64, Failure> {
    let ast = loader.parse(entry).map_err(error::failure)?;
    let at = At {
        loader,
        file: entry.to_string(),
    };
    let context = Context {
        loader,
        registrations: Some(registrations),
    };
    Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        configure(&mut eval, &at).map_err(|error| Failure {
            file: Some(entry.to_string()),
            message: error.to_string(),
            ..Failure::default()
        })?;
        eval.extra = Some(&context);
        let result = eval.eval_module(ast, loader.globals());
        PEAK.set(PEAK.get().max(eval.heap().peak_allocated_bytes()));
        result.map_err(error::failure)?;
        Ok(eval.get_total_tick_count())
    })
}

/// What starlark's tick-budget error says. It has no span or call stack.
pub const TICKS_EXCEEDED: &str = "ticks has been exceeded";

/// The statement evaluation is at, as cigen reports it.
pub struct Spot {
    pub file: String,
    /// 1-based
    pub line: usize,
    /// The function it's in, or `None` at a file's top level
    pub function: Option<String>,
}

thread_local! {
    /// Where evaluation is, entries and helpers alike. Thread-local so the allocator and the
    /// panic hook can read it ([`exit_with`]): evaluation runs on one thread.
    static POSITION: RefCell<Position> = RefCell::default();
    /// The most any file's evaluation held on its heap, in bytes, for the test that measures it
    static PEAK: Cell<usize> = const { Cell::new(0) };
}

/// The statement evaluation is at, if it has started one. `None` too while the place is being
/// recorded, which the allocator may interrupt.
pub fn spot() -> Option<Spot> {
    POSITION.with(|position| position.try_borrow().ok()?.spot())
}

/// The entry file being evaluated, for a failure before any statement starts.
fn entry() -> Option<String> {
    POSITION.with(|position| position.try_borrow().ok()?.entry.clone())
}

/// Answers `failed` at the statement evaluation is at, and exits: for what can't return an
/// error (the allocator, a panic). Before any statement starts (starlark builds a constant
/// expression as it compiles), the file is the entry's.
pub fn exit_with(mut message: String, suggestion: Option<String>) -> ! {
    let spot = spot();
    if let Some(function) = spot.as_ref().and_then(|spot| spot.function.as_ref()) {
        message.push_str(&format!(", in `{function}`"));
    }
    let failure = Failure {
        file: spot.as_ref().map(|spot| spot.file.clone()).or_else(entry),
        line: spot.as_ref().map(|spot| spot.line),
        message,
        suggestion,
    };
    let mut out = std::io::stdout().lock();
    if let Ok(line) = serde_json::to_string(&Out::Failed(&failure)) {
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
    std::process::exit(1)
}

/// The most any file's evaluation in this thread held on starlark's heap, in bytes.
#[cfg(test)]
pub fn peak() -> usize {
    PEAK.get()
}

/// Where evaluation is: the last statement started and the function it's in, for the limits'
/// errors, which have neither. A loop whose body is `pass` starts no statement as it
/// spins, so the last one started is the loop itself.
#[derive(Default)]
pub struct Position {
    /// The entry file whose evaluation this is
    entry: Option<String>,
    span: Option<FileSpan>,
    /// The call stack's depth when `function` was read
    depth: usize,
    function: Option<String>,
}

impl Position {
    pub fn spot(&self) -> Option<Spot> {
        let span = self.span.as_ref()?;
        Some(Spot {
            file: span.filename().to_string(),
            line: span.resolve_span().begin.line + 1,
            function: self.function.clone(),
        })
    }
}

/// Records each statement's place in a [`Position`]: an `Arc` clone, plus the function's name
/// when a call or a return changed the stack's depth.
struct Track;

impl<'e> BeforeStmtFuncDyn<'e> for Track {
    fn call<'v>(
        &mut self,
        span: FileSpanRef,
        _continued: bool,
        eval: &mut Evaluator<'v, '_, 'e>,
    ) -> starlark::Result<()> {
        POSITION.with_borrow_mut(|position| record(position, span, eval));
        Ok(())
    }
}

fn record(position: &mut Position, span: FileSpanRef, eval: &Evaluator) {
    position.span = Some(span.to_file_span());
    let depth = eval.call_stack_count();
    if depth != position.depth {
        position.depth = depth;
        // `call_stack_top_frame` names the frame's caller's value; `call_stack` names the
        // functions themselves, innermost last.
        position.function = eval
            .call_stack()
            .frames
            .pop()
            .map(|frame| frame.name)
            .filter(|name| !name.starts_with('<'));
    }
}

/// The limits and handlers every evaluation runs with, entries and loaded helpers alike.
pub fn configure<'a>(eval: &mut Evaluator<'_, 'a, '_>, at: &'a At<'a>) -> anyhow::Result<()> {
    eval.set_max_callstack_size(MAX_CALL_STACK)?;
    eval.set_max_tick_count(TICK_BUDGET)?;
    eval.set_max_heap_size(memory::HEAP_LIMIT)?;
    // `before_stmt_for_dap`, starlark's hook for its debugger, records each statement's place:
    // the tick budget's and the heap limit's errors carry no span or call stack, so without it
    // they couldn't say where a runaway loop is. It's hidden from starlark's docs, not public
    // API; Cargo.lock pins the version, so a change to it fails the build, and the tick tests
    // (a helper's `spin()` at lib/slow.star:2) fail if it stops reporting the place.
    eval.before_stmt_for_dap(BeforeStmtFunc::from_dyn(Box::new(Track)));
    eval.set_print_handler(&builtins::STDERR);
    eval.set_loader(at);
    Ok(())
}
