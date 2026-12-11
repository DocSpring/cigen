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
use starlark::environment::Module;
use starlark::eval::{Evaluator, FileLoader};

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
    run_entry(loader, entry, registrations).map_err(|mut failure| {
        // A helper's error is the helper's, not the `load()` that passed it on. One without a
        // span (the tick budget's) belongs to the file being evaluated.
        if let Some((file, line)) = loader.failed_in() {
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

/// The limits and handlers every evaluation runs with, entries and loaded helpers alike.
pub fn configure<'a>(
    eval: &mut Evaluator<'_, 'a, '_>,
    loader: &'a dyn FileLoader,
) -> anyhow::Result<()> {
    eval.set_max_callstack_size(MAX_CALL_STACK)?;
    eval.set_max_tick_count(TICK_BUDGET)?;
    eval.set_print_handler(&builtins::STDERR);
    eval.set_loader(loader);
    Ok(())
}
