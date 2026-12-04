//! Commands hidden in a neutral command's arguments: the options that run a command
//! (`find -exec`, `git rebase --exec`, awk's `system`, sed's `e`) and settings that name one
//! (`alias`, `git config core.hooksPath`, `export GIT_SSH_COMMAND=`). A toolchain's own
//! commands are in `super::family`.
use super::sed;
use super::subcommands::{GH, GIT};
use super::words::{GIT_CONFIG_PLAIN, names_a_command};

pub(super) enum Arguments<'a> {
    /// Nothing hidden.
    Plain,
    /// Commands to read, each a word list.
    Run(Vec<&'a [String]>),
    /// Something cigen can't see into: why, after the command's name.
    Opaque(&'static str),
}

pub(super) fn neutral_arguments<'a>(word: &str, args: &'a [String]) -> Arguments<'a> {
    match word {
        "find" if has_option(args, &["-execdir", "-okdir"]) => {
            Arguments::Opaque("runs a command in each file's directory")
        }
        "find" => {
            let runs: Vec<&[String]> = args
                .iter()
                .enumerate()
                .filter(|(_, arg)| matches!(arg.as_str(), "-exec" | "-ok"))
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
        "alias" if args.iter().any(|arg| arg.contains('=')) => {
            Arguments::Opaque("defines an alias, which can run anything")
        }
        "export" | "declare" | "typeset" | "readonly"
            if args.iter().any(|arg| {
                arg.split_once('=')
                    .is_some_and(|(name, _)| names_a_command(name))
            }) =>
        {
            Arguments::Opaque("sets a variable that names a command to run")
        }
        "sort" if has_option(args, &["--compress-program"]) => {
            Arguments::Opaque("runs a command named in its options")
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
        "config" => config_names_a_command(rest),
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

/// `git config <key> <value>` setting a key that can name a command (`core.hooksPath`,
/// `alias.*`, `core.pager`): any key that isn't known to be plain.
fn config_names_a_command(args: &[String]) -> bool {
    let reads = [
        "--get",
        "--get-all",
        "--get-regexp",
        "--list",
        "-l",
        "--unset",
        "--unset-all",
        "--name-only",
        "--show-origin",
    ];
    if args.iter().any(|arg| reads.contains(&arg.as_str())) {
        return false;
    }
    let positionals: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-')).collect();
    let [key, _value, ..] = positionals.as_slice() else {
        return false; // reading a key
    };
    let key = key.to_lowercase();
    !GIT_CONFIG_PLAIN
        .iter()
        .any(|plain| key == *plain || (plain.ends_with('.') && key.starts_with(plain)))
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
pub(super) fn has_option(args: &[String], options: &[&str]) -> bool {
    args.iter().any(|arg| {
        options.iter().any(|option| {
            arg == option
                || (option.starts_with("--") && arg.starts_with(&format!("{option}=")))
                || (!option.starts_with("--") && arg.starts_with(option) && arg.len() > 2)
        })
    })
}

/// The words from the first that isn't an option (or `--`).
pub(super) fn after_flags(args: &[String]) -> &[String] {
    let start = args
        .iter()
        .position(|arg| !arg.starts_with('-'))
        .unwrap_or(args.len());
    &args[start..]
}
