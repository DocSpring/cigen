use std::io::{BufReader, stdin, stdout};
use std::process::ExitCode;

fn main() -> ExitCode {
    let host = cigen_starlark::Host::new(Box::new(BufReader::new(stdin())), Box::new(stdout()));
    match cigen_starlark::serve(host) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cigen-starlark: {error:#}");
            ExitCode::FAILURE
        }
    }
}
