use std::io::{BufReader, stdin, stdout};
use std::process::ExitCode;

/// Holds the evaluator under its memory ceiling (`memory`).
#[global_allocator]
static ALLOCATOR: cigen_starlark::memory::Counted = cigen_starlark::memory::Counted;

fn main() -> ExitCode {
    // A panic is a bug in the evaluator or starlark: cigen still gets `failed`, at the place
    // evaluation was, never "stopped answering".
    std::panic::set_hook(Box::new(|info| {
        cigen_starlark::exit_with(
            format!("cigen-starlark failed: {info}"),
            Some("This is a bug in cigen-starlark: report it with the `.star` files.".into()),
        )
    }));
    // Where the address space is limited (`ulimit -v`, strict overcommit) the full stack may not
    // be reserved: a smaller one only lowers how deep a printed value may nest, and the thread
    // already running has the platform's own.
    let serving = [cigen_starlark::STACK, cigen_starlark::STACK / 16]
        .into_iter()
        .find_map(|size| {
            std::thread::Builder::new()
                .name("evaluate".into())
                .stack_size(size)
                .spawn(serve)
                .ok()
        });
    let result = match serving {
        // The panic hook has answered and exited before a join could see a panic.
        Some(thread) => thread
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("evaluation panicked"))),
        None => serve(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cigen-starlark: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> anyhow::Result<()> {
    let host = cigen_starlark::Host::new(Box::new(BufReader::new(stdin())), Box::new(stdout()));
    cigen_starlark::serve(host)
}
