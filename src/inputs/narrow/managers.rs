//! npm's package managers, for `super::commands::judge`: which of their commands install, run
//! a `package.json` script, or run something cigen doesn't read.

use super::commands::{Verdict, unknown};
use super::lists::{ELSEWHERE, MANAGER_FINE, MANAGER_RUNS};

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
    let quiet = args.iter().any(|arg| arg == "--ignore-scripts");
    let install = if quiet {
        Verdict::Fine
    } else {
        Verdict::Install
    };
    let position = args.iter().position(|arg| !arg.starts_with('-'));
    let Some(position) = position else {
        let asks = args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--version" | "-v" | "--help"));
        return if program == "yarn" && !asks {
            install
        } else {
            Verdict::Fine
        };
    };
    match args[position].as_str() {
        "install" | "i" | "ci" | "add" => install,
        "run" | "run-script" => match args[position + 1..]
            .iter()
            .find(|arg| !arg.starts_with('-'))
        {
            Some(name) => Verdict::Script(name.clone()),
            None => Verdict::Fine,
        },
        "test" if program == "bun" => Verdict::RunsProject("node"),
        name @ ("test" | "start" | "stop" | "restart") => Verdict::Script(name.to_string()),
        "t" if program == "npm" => Verdict::Script("test".to_string()),
        sub if MANAGER_FINE.contains(&sub) => Verdict::Fine,
        sub if MANAGER_RUNS.contains(&sub) => unknown(command),
        _ if program == "npm" => unknown(command),
        // `yarn build`, `pnpm lint`: a script by its name, or a program in `node_modules/.bin`,
        // which the script lookup refuses.
        name => Verdict::Script(name.to_string()),
    }
}
