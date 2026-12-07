//! What the top-level `narrow_inputs` default makes of one command: a program that starts
//! nothing else, a toolchain's own command, a package script to read, or something that may
//! start any tool. Only what is listed here is known; everything else leaves the job alone.

/// What a command does, for the default.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// It starts no tool of another toolchain.
    Fine,
    /// A toolchain's own build, install-the-project, lint or test command. It runs project code
    /// (a `build.rs`, a spec, a build backend), which may start another toolchain's tools, so
    /// the default leaves its job alone; a job's own statement covers it.
    RunsProject(&'static str),
    /// It runs the `package.json` script named.
    Script(String),
    /// A package install, which runs `package.json` lifecycle scripts.
    Install,
    /// It may start any tool; why.
    Unknown(String),
}

use super::lists::{
    ELSEWHERE, GIT, INTERPRETERS, READS_NO_FILE, RUNNER_OPTIONS, RUNNERS, STARTS_NOTHING, TAR_RUNS,
};
use super::managers::manager;
use super::options::unknown_option;
use super::trust::FAMILY;

pub(super) fn unknown(command: &[String]) -> Verdict {
    let shown = command
        .iter()
        .take(3)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    Verdict::Unknown(format!("it runs `{shown}`, which may start any tool"))
}

/// The subcommand: the first argument, or the second after cargo's `+toolchain`. An option
/// before it (`go -C dir test`, `poetry -n run`) leaves none, since what the option takes as
/// its value isn't known.
fn subcommand(args: &[String]) -> Option<&str> {
    let first = args.first().map(String::as_str);
    let word = if first.is_some_and(|arg| arg.starts_with('+')) {
        args.get(1).map(String::as_str)
    } else {
        first
    };
    word.filter(|arg| !arg.starts_with('-'))
}

/// `verdict`, or why an option in `args` leaves the job alone.
fn checked(program: &str, sub: Option<&str>, args: &[String], verdict: Verdict) -> Verdict {
    match unknown_option(program, sub, args) {
        Some(why) => Verdict::Unknown(why),
        None => verdict,
    }
}

/// Whether `arg` names the checkout's root, or files in it by a pattern: `.`, `*`, `$PWD`,
/// `$GITHUB_WORKSPACE`, a path that climbs, a glob with no directory.
fn whole_tree(arg: &str) -> bool {
    let arg = arg.trim_matches(['"', '\'']);
    let bare = arg.strip_prefix("./").unwrap_or(arg);
    matches!(
        bare,
        "." | "" | "$PWD" | "${PWD}" | "$GITHUB_WORKSPACE" | "${GITHUB_WORKSPACE}" | "~/project"
    ) || arg.contains("..")
        || arg.contains("$(")
        || arg.contains('`')
        || (!bare.contains('/') && bare.contains(['*', '?', '[']))
}

/// What `command` (a program and its arguments, as `strict_programs` gives them) does.
pub(super) fn judge(command: &[String]) -> Verdict {
    let Some((program, args)) = command.split_first() else {
        return Verdict::Fine;
    };
    let program = program.as_str();
    let sub = subcommand(args);
    let version =
        args.len() == 1 && matches!(args[0].as_str(), "--version" | "-v" | "-V" | "-version");
    let first = args.first().map(String::as_str);
    let runner = RUNNERS
        .iter()
        .find(|(tool, then)| *tool == program && (then.is_empty() || first == Some(*then)));
    if let Some((_, then)) = runner
        && !first.is_some_and(|arg| ELSEWHERE.contains(&arg))
    {
        // The command it runs is judged on its own (`strict_programs` gives it), as the first
        // word after the runner's options: only options that take no value may stand there.
        let allowed = (RUNNER_OPTIONS.iter().find(|(tool, _)| *tool == program))
            .map_or(&[][..], |(_, options)| *options);
        let rest = &args[usize::from(!then.is_empty())..];
        let option = (rest.iter().take_while(|arg| arg.starts_with('-')))
            .find(|arg| *arg != "--" && !allowed.contains(&arg.as_str()));
        return match option {
            Some(option) => Verdict::Unknown(format!(
                "it runs `{program}` with `{option}`, an option cigen doesn't know, so the command it runs may not be the one cigen reads"
            )),
            None => Verdict::Fine,
        };
    }
    match program {
        "git" => {
            let first = args.first().map(String::as_str);
            return match first {
                Some(sub)
                    if GIT.contains(&sub)
                        && !args.iter().any(|arg| {
                            arg.starts_with("--exec")
                                || arg.starts_with("--ext-diff")
                                || arg.starts_with("--upload-pack")
                        }) =>
                {
                    Verdict::Fine
                }
                Some("--version") => Verdict::Fine,
                _ => unknown(command),
            };
        }
        "tar"
            if args
                .iter()
                .any(|arg| TAR_RUNS.iter().any(|option| arg.starts_with(option))) =>
        {
            return unknown(command);
        }
        "npm" | "pnpm" | "yarn" => return manager(program, args, command),
        "bun" if !version && sub.is_some() => return manager(program, args, command),
        "composer" => {
            let quiet = args.iter().any(|arg| arg == "--no-scripts");
            return match sub {
                Some("install" | "update") if quiet => checked(program, sub, args, Verdict::Fine),
                None if version => Verdict::Fine,
                _ => unknown(command),
            };
        }
        "brew" => {
            return match sub {
                Some("install") => checked(program, sub, args, Verdict::Fine),
                None if version => Verdict::Fine,
                _ => unknown(command),
            };
        }
        "python" | "python2" | "python3" if args.first().is_some_and(|arg| arg == "-m") => {
            return match args.get(1).map(String::as_str) {
                Some("venv") => Verdict::Fine,
                Some(module @ ("pip" | "pytest")) => {
                    let mut inner = vec![module.to_string()];
                    inner.extend(args[2..].iter().cloned());
                    judge(&inner)
                }
                _ => unknown(command),
            };
        }
        _ => {}
    }
    if INTERPRETERS.contains(&program) {
        return if version {
            Verdict::Fine
        } else {
            unknown(command)
        };
    }
    if STARTS_NOTHING.contains(&program) {
        // `grep -r` with no path reads the directory it runs in.
        let recursive = program.ends_with("grep")
            && args.iter().any(|arg| {
                arg.starts_with("--recursive")
                    || arg.starts_with("--dereference-recursive")
                    || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains(['r', 'R']))
            });
        let reads = !READS_NO_FILE.contains(&program)
            && (recursive || args.iter().any(|arg| whole_tree(arg)));
        return if reads {
            Verdict::Unknown(format!(
                "`{program}` reads files of the checkout's root that cigen doesn't name"
            ))
        } else {
            checked(program, None, args, Verdict::Fine)
        };
    }
    for (family, tool, fine, runs_project) in FAMILY {
        if *tool != program {
            continue;
        }
        let key = sub.or(args.first().map(String::as_str)).unwrap_or("");
        let listed = |list: &[&str]| list.contains(&"") || list.contains(&key);
        // Installing the project itself builds it.
        // Installing the project itself, or what a requirements file names, builds it.
        // Joined spellings too: `-e.`, `--editable=.`, `-rrequirements.txt`.
        let project = matches!(program, "pip" | "pip3")
            && args.iter().any(|arg| {
                [
                    "-e",
                    "--editable",
                    "-r",
                    "--requirement",
                    "-c",
                    "--constraint",
                ]
                .iter()
                .any(|option| arg.starts_with(option))
                    || arg.starts_with('.')
                    || arg.contains('/')
            });
        if version {
            return Verdict::Fine;
        }
        if listed(fine) && !project {
            return checked(program, sub, args, Verdict::Fine);
        }
        if listed(runs_project) || (listed(fine) && project && !runs_project.is_empty()) {
            return Verdict::RunsProject(family);
        }
    }
    unknown(command)
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
