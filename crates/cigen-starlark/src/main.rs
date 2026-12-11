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
    let serving = std::thread::Builder::new()
        .name("evaluate".into())
        .stack_size(cigen_starlark::STACK)
        .spawn(|| {
            let host =
                cigen_starlark::Host::new(Box::new(BufReader::new(stdin())), Box::new(stdout()));
            cigen_starlark::serve(host)
        });
    match serving.map(|thread| thread.join()) {
        Ok(Ok(Ok(()))) => ExitCode::SUCCESS,
        Ok(Ok(Err(error))) => {
            eprintln!("cigen-starlark: {error:#}");
            ExitCode::FAILURE
        }
        Ok(Err(_)) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("cigen-starlark: can't start evaluating: {error}");
            ExitCode::FAILURE
        }
    }
}
