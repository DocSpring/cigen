//! Running the entry files: each top-level `.star` file of the config, in the order cigen sends.
//!
//! Entries and the helpers they `load()` build config only through `cigen.job`, `cigen.command`,
//! `cigen.template` and `cigen.workflow`. Nothing reads back what's been registered, so the order
//! entries run in changes nothing. Recursion is bounded by the call stack and loops by a tick
//! budget, both fixed numbers, so the same commit always builds the same config.

use crate::builtins::{self, Context, Registrations};
use crate::error;
use crate::loader::{At, Loader};
use crate::protocol::{Failure, Registration};
use starlark::codemap::{FileSpan, FileSpanRef};
use starlark::environment::Module;
use starlark::eval::{BeforeStmtFunc, BeforeStmtFuncDyn, Evaluator};
use std::cell::RefCell;
use std::rc::Rc;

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
    *loader.position().borrow_mut() = Position::default();
    run_entry(loader, entry, registrations).map_err(|mut failure| {
        let spot = loader.position().borrow().spot();
        let failed_in = loader.failed_in();
        // The tick budget's error has no span: it's where the last statement ran, in the
        // function that ran it, which may be a helper's called from the entry.
        if let Some(spot) = spot.filter(|_| failure.message.contains(TICKS_EXCEEDED)) {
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
        eval.eval_module(ast, loader.globals())
            .map_err(error::failure)?;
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

/// Where evaluation is: the last statement started and the function it's in, for the tick
/// budget's error, which has neither. A loop whose body is `pass` starts no statement as it
/// spins, so the last one started is the loop itself.
#[derive(Default)]
pub struct Position {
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
struct Track(Rc<RefCell<Position>>);

impl<'e> BeforeStmtFuncDyn<'e> for Track {
    fn call<'v>(
        &mut self,
        span: FileSpanRef,
        _continued: bool,
        eval: &mut Evaluator<'v, '_, 'e>,
    ) -> starlark::Result<()> {
        let mut position = self.0.borrow_mut();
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
        Ok(())
    }
}

/// The limits and handlers every evaluation runs with, entries and loaded helpers alike.
pub fn configure<'a>(eval: &mut Evaluator<'_, 'a, '_>, at: &'a At<'a>) -> anyhow::Result<()> {
    eval.set_max_callstack_size(MAX_CALL_STACK)?;
    eval.set_max_tick_count(TICK_BUDGET)?;
    // starlark marks the statement hook as its debugger's, not public API; Cargo.lock pins the
    // version, so a change to it fails the build rather than this.
    eval.before_stmt_for_dap(BeforeStmtFunc::from_dyn(Box::new(Track(
        at.loader.position(),
    ))));
    eval.set_print_handler(&builtins::STDERR);
    eval.set_loader(at);
    Ok(())
}
