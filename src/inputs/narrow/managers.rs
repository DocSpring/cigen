//! npm's package managers, for `super::commands::judge`: which of their commands install, run
//! a `package.json` script, or run something cigen doesn't read.

use super::commands::{Verdict, unknown};
use super::lists::{ELSEWHERE, MANAGER_FINE, MANAGER_RUNS};
use super::options::unknown_option;

/// What an npm, pnpm, yarn or bun command does.
pub(super) fn manager(program: &str, args: &[String], command: &[String]) -> Verdict {
    if args.iter().any(|arg| {
        ELSEWHERE.iter().any(|option| {
            arg == option
                || arg
                    .strip_prefix(option)
                    .is_some_and(|rest| rest.starts_with('='))
        })
    }) {
        return Verdict::Unknown(format!(
            "it runs `{program}` in another directory or a workspace's packages, whose scripts cigen doesn't resolve"
        ));
    }
    let (verdict, end) = what(program, args, command);
    if matches!(verdict, Verdict::Unknown(_) | Verdict::RunsProject(_)) {
        return verdict;
    }
    if let Some(why) = unknown_option(program, None, &args[..end]) {
        return Verdict::Unknown(why);
    }
    if end < args.len() {
        return Verdict::Unknown(format!(
            "it passes `{}` to a package script, which cigen reads only as `package.json` writes it",
            args[end]
        ));
    }
    verdict
}

/// What the command does, and where the arguments it passes to a package script start (the
/// end of the arguments when it runs none).
fn what(program: &str, args: &[String], command: &[String]) -> (Verdict, usize) {
    let quiet = args.iter().any(|arg| arg == "--ignore-scripts");
    let install = if quiet {
        Verdict::Fine
    } else {
        Verdict::Install
    };
    let all = args.len();
    let position = args.iter().position(|arg| !arg.starts_with('-'));
    let Some(position) = position else {
        let asks = args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--version" | "-v" | "--help"));
        return if program == "yarn" && !asks {
            (install, all)
        } else {
            (Verdict::Fine, all)
        };
    };
    let script = |name: &str, at: usize| (Verdict::Script(name.to_string()), at + 1);
    match args[position].as_str() {
        "install" | "i" | "ci" | "add" => (install, all),
        "run" | "run-script" => {
            match (args[position + 1..].iter().enumerate()).find(|(_, arg)| !arg.starts_with('-')) {
                Some((at, name)) => script(name, position + 1 + at),
                None => (Verdict::Fine, all),
            }
        }
        "test" if program == "bun" => (Verdict::RunsProject("node"), all),
        name @ ("test" | "start" | "stop" | "restart") => script(name, position),
        "t" if program == "npm" => script("test", position),
        sub if MANAGER_FINE.contains(&sub) => (Verdict::Fine, all),
        sub if MANAGER_RUNS.contains(&sub) => (unknown(command), all),
        // npm runs no script by a bare name; bun's own subcommands (`bun build`, its bundler)
        // aren't the package's scripts.
        _ if matches!(program, "npm" | "bun") => (unknown(command), all),
        // `yarn build`, `pnpm lint`: a script by its name, or a program in `node_modules/.bin`,
        // which the script lookup refuses.
        name => script(name, position),
    }
}
