//! Commands hidden in another command's arguments: what a runner (`bundle exec`, `npx`,
//! `uv run`) runs, the subcommands that run project code (`cargo xtask`, `go generate`), and
//! the options of neutral commands that run a command (`find -exec`, `git rebase --exec`,
//! awk's `system`, sed's `e`).
use super::sed;
use super::subcommands::{CARGO, COREPACK, GH, GIT, GO};

pub(super) enum Arguments<'a> {
    /// Nothing hidden.
    Plain,
    /// Commands to read, each a word list.
    Run(Vec<&'a [String]>),
    /// Something cigen can't see into: why, after the command's name.
    Opaque(&'static str),
}

/// A family command's subcommands that run another command, which comes after them.
const RUNNERS: &[(&str, &[&str])] = &[
    ("bun", &["exec", "x"]),
    ("bundle", &["exec"]),
    ("bundler", &["exec"]),
    ("npm", &["exec", "x"]),
    ("pipenv", &["run"]),
    ("pnpm", &["dlx", "exec"]),
    ("poetry", &["run"]),
    ("uv", &["run"]),
    ("yarn", &["dlx", "exec"]),
];

/// Family commands whose first word is the command they run.
const WHOLE_RUNNERS: &[&str] = &["bunx", "npx", "pnpx", "uvx"];

pub(super) fn family_arguments<'a>(word: &str, args: &'a [String]) -> Arguments<'a> {
    if WHOLE_RUNNERS.contains(&word) {
        return Arguments::Run(vec![after_flags(args)]);
    }
    if let Some((_, subcommands)) = RUNNERS.iter().find(|(runner, _)| *runner == word)
        && let Some(index) = args
            .iter()
            .position(|arg| subcommands.contains(&arg.as_str()))
    {
        return Arguments::Run(vec![after_flags(&args[index + 1..])]);
    }
    let subcommand = args
        .iter()
        .find(|arg| !arg.starts_with(['-', '+']))
        .map(String::as_str);
    match (word, subcommand) {
        ("corepack", Some(sub)) if !COREPACK.contains(&sub) => {
            Arguments::Run(vec![after_flags(args)])
        }
        ("cargo", Some(sub)) if !CARGO.contains(&sub) => {
            Arguments::Opaque("runs a subcommand or alias that runs code cigen can't see")
        }
        ("go", Some(sub)) if !GO.contains(&sub) => {
            Arguments::Opaque("runs a subcommand that runs code cigen can't see")
        }
        ("go", _) if has_option(args, &["-exec", "-toolexec", "-vettool"]) => {
            Arguments::Opaque("runs a tool named in its options")
        }
        _ => Arguments::Plain,
    }
}

pub(super) fn neutral_arguments<'a>(word: &str, args: &'a [String]) -> Arguments<'a> {
    match word {
        "find" => {
            let runs: Vec<&[String]> = args
                .iter()
                .enumerate()
                .filter(|(_, arg)| matches!(arg.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir"))
                .map(|(index, _)| &args[index + 1..(index + 2).min(args.len())])
                .collect();
            if runs.is_empty() {
                Arguments::Plain
            } else {
                Arguments::Run(runs)
            }
        }
        "git" => git(args),
        "gh" => match args.iter().find(|arg| !arg.starts_with('-')) {
            Some(sub) if !GH.contains(&sub.as_str()) => {
                Arguments::Opaque("runs an alias or extension cigen can't see")
            }
            _ => Arguments::Plain,
        },
        "awk" => {
            let script_runs = args.iter().any(|arg| {
                !arg.starts_with('-')
                    && (arg.contains("system") || arg.contains("getline") || arg.contains('|'))
            });
            if script_runs || has_option(args, &["-f", "--file", "-E", "--exec", "-i", "--include"])
            {
                Arguments::Opaque("runs an awk program that can run commands")
            } else {
                Arguments::Plain
            }
        }
        "sed" if !sed::is_plain(args) => {
            Arguments::Opaque("runs a sed program that can run commands")
        }
        "tar" if tar_runs(args) => Arguments::Opaque("runs a command named in its options"),
        "rsync"
            if has_option(args, &["--rsh", "--rsync-path"])
                || args.iter().any(|arg| {
                    arg.starts_with('-') && !arg.starts_with("--") && arg.contains('e')
                }) =>
        {
            Arguments::Opaque("runs a command named in its options")
        }
        "ssh" | "scp"
            if has_option(args, &["-F", "-S"])
                || args
                    .iter()
                    .any(|arg| arg.contains("Command") || arg.contains("Match")) =>
        {
            Arguments::Opaque("runs a local command named in its options")
        }
        _ => Arguments::Plain,
    }
}

fn git(args: &[String]) -> Arguments<'_> {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        match arg.as_str() {
            "-C" | "--git-dir" | "--work-tree" | "--namespace" => index += 2,
            "-c" | "--config-env" => {
                return Arguments::Opaque("sets config, which can name commands to run");
            }
            arg if arg.starts_with("--exec-path") || arg.starts_with("--config-env") => {
                return Arguments::Opaque("sets config, which can name commands to run");
            }
            arg if arg.starts_with('-') => index += 1,
            _ => break,
        }
    }
    let Some(sub) = args.get(index).map(String::as_str) else {
        return Arguments::Plain;
    };
    let rest = &args[index + 1..];
    let first = rest.first().map(String::as_str);
    let runs = match sub {
        _ if !GIT.contains(&sub) => true,
        "submodule" => first == Some("foreach"),
        "bisect" => first == Some("run"),
        "rebase" => rest
            .iter()
            .any(|arg| arg == "-x" || arg.starts_with("--exec") || arg == "-i"),
        "grep" => rest
            .iter()
            .any(|arg| arg.starts_with("-O") || arg.starts_with("--open-files-in-pager")),
        _ => false,
    };
    if runs {
        Arguments::Opaque("runs an alias or a command named in its arguments")
    } else {
        Arguments::Plain
    }
}

/// tar's options that run a program: `--to-command`, `-I`/`--use-compress-program`, scripts.
fn tar_runs(args: &[String]) -> bool {
    let long = [
        "--to-command",
        "--use-compress-program",
        "--checkpoint-action",
        "--info-script",
        "--new-volume-script",
        "--rsh-command",
        "--rmt-command",
    ];
    args.iter().enumerate().any(|(index, arg)| {
        long.iter().any(|option| arg.starts_with(option))
            || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains(['I', 'F']))
            || (index == 0 && !arg.starts_with('-') && arg.contains(['I', 'F']))
    })
}

/// Whether any argument is one of `options`, or one of them with its value attached.
fn has_option(args: &[String], options: &[&str]) -> bool {
    args.iter().any(|arg| {
        options.iter().any(|option| {
            arg == option
                || (option.starts_with("--") && arg.starts_with(&format!("{option}=")))
                || (!option.starts_with("--") && arg.starts_with(option) && arg.len() > 2)
        })
    })
}

/// The words from the first that isn't an option (or `--`).
fn after_flags(args: &[String]) -> &[String] {
    let start = args
        .iter()
        .position(|arg| !arg.starts_with('-'))
        .unwrap_or(args.len());
    &args[start..]
}
