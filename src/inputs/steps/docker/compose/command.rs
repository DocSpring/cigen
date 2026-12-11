//! Finding compose commands in a script's shell words: `docker compose`, `podman compose`,
//! `nerdctl compose`, `docker-compose` and `podman-compose`, past each tool's global options; the
//! compose files and env files their options name; and the subcommands that give services the
//! project's files (`run`, `up`, `create`, `watch`, and `build`, which reads build contexts),
//! with `run`'s own mounts.

use super::super::globals::{after_globals, is_tool};
use super::super::mounts::{Mount, read_mounts};
use super::super::parse::without_redirections;
use crate::inputs::paths::SEPARATORS;

/// One compose command that gives services the project's files.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs::steps) enum Compose {
    /// What it reads: the `-f` files as written, in order (none for compose's default names, or
    /// `COMPOSE_FILE`), its `--env-file`s, and `run`'s own mounts.
    Reads {
        files: Vec<String>,
        env_files: Vec<String>,
        mounts: Vec<Mount>,
    },
    /// A compose command cigen can't follow, and why.
    Unreadable(String),
}

/// Compose's own options before the subcommand that take a value, and those that take none.
const VALUES: &[&str] = &[
    "-p",
    "--project-name",
    "--profile",
    "--ansi",
    "--progress",
    "--parallel",
];
const FLAGS: &[&str] = &[
    "--compatibility",
    "--dry-run",
    "--all-resources",
    "--verbose",
];

/// The compose commands in `tokens` that give services the project's files, in order.
pub(in crate::inputs::steps) fn composes(tokens: &[String]) -> Vec<Compose> {
    let named = tokens.iter().any(|token| token.contains("COMPOSE_FILE"));
    tokens
        .split(|token| SEPARATORS.contains(&token.as_str()))
        .filter_map(|command| compose_in(&without_redirections(command)))
        .map(|found| match found {
            Compose::Reads { .. } if named => Compose::Unreadable(
                "`COMPOSE_FILE`, which names the compose files where cigen can't read it"
                    .to_string(),
            ),
            found => found,
        })
        .collect()
}

/// The compose command a command runs, wherever the program stands in it.
fn compose_in(words: &[&str]) -> Option<Compose> {
    for (index, word) in words.iter().enumerate() {
        let program = word.rsplit('/').next().unwrap_or(word);
        let args = &words[index + 1..];
        if matches!(program, "docker-compose" | "podman-compose") {
            return options(program, args);
        }
        if !is_tool(program) {
            continue;
        }
        match after_globals(program, args) {
            Ok(["compose", rest @ ..]) => return options(&format!("{program} compose"), rest),
            Ok(_) => {}
            Err(why) if args.contains(&"compose") => return Some(Compose::Unreadable(why)),
            Err(_) => {}
        }
    }
    None
}

/// Compose's options, then its subcommand.
fn options(program: &str, args: &[&str]) -> Option<Compose> {
    let mut files = Vec::new();
    let mut env_files = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index).copied() {
        index += 1;
        if !arg.starts_with('-') {
            let mounts = match arg {
                // `run`'s own `-v` and `--mount`, before the service, are the container's too.
                "run" => read_mounts(program, &args[index..]),
                "up" | "create" | "watch" | "build" => Vec::new(),
                _ => return None,
            };
            return Some(Compose::Reads {
                files,
                env_files,
                mounts,
            });
        }
        let (list, value) = if arg == "-f" || arg == "--file" {
            index += 1;
            (&mut files, args.get(index - 1).copied())
        } else if let Some(file) = arg.strip_prefix("--file=") {
            (&mut files, Some(file))
        } else if let Some(file) = arg.strip_prefix("-f").filter(|_| !arg.starts_with("--")) {
            (&mut files, Some(file.strip_prefix('=').unwrap_or(file)))
        } else if arg == "--env-file" {
            index += 1;
            (&mut env_files, args.get(index - 1).copied())
        } else if let Some(file) = arg.strip_prefix("--env-file=") {
            (&mut env_files, Some(file))
        } else if arg == "--project-directory" || arg.starts_with("--project-directory=") {
            return Some(Compose::Unreadable(format!(
                "`{program} --project-directory`, which moves where compose reads its files from"
            )));
        } else if VALUES.contains(&arg) {
            index += 1;
            continue;
        } else if FLAGS.contains(&arg)
            || (arg.split_once('='))
                .is_some_and(|(name, _)| name.starts_with("--") || VALUES.contains(&name))
        {
            continue;
        } else {
            // An option cigen doesn't know may take a value it would read as the subcommand.
            return Some(Compose::Unreadable(format!(
                "`{program} {arg}`, an option cigen doesn't know before what may start services"
            )));
        };
        match value {
            Some(value) if !value.is_empty() && !value.contains(['$', '`', '*', '?', '~']) => {
                list.push(value.to_string());
            }
            _ => {
                return Some(Compose::Unreadable(format!(
                    "`{program} {arg} {}`, a file cigen can't place",
                    value.unwrap_or_default()
                )));
            }
        }
    }
    None
}
