//! Project files a compose command's services are given (#632): `docker compose run|up|create`
//! (`docker-compose`, `podman compose`, `podman-compose`) starts the services its compose file
//! names, with the bind mounts, build contexts, env files, configs and secrets that file names.
//! cigen hashes the compose file (and the override file beside it, which compose merges in) and
//! every project file those name, as `docker run`'s mounts are (`mounts`). The job always runs
//! when cigen can't tell which file compose reads (`-f` that isn't a literal, `--project-directory`,
//! `COMPOSE_FILE`), can't find or parse it, or can't place a path it names (a variable,
//! `extends`, `include`, a remote build context). Named volumes, tmpfs and images hold nothing of
//! the commit's.

use super::super::Walk;
use super::parse::{GLOBAL_FLAGS, GLOBAL_VALUES, without_redirections};
use crate::inputs::paths::{SEPARATORS, resolve_each};
use serde_yaml::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// One compose command that starts services.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs::steps) enum Compose {
    /// The `-f` files as written, in order; none for compose's default names.
    Files(Vec<String>),
    /// A compose command cigen can't follow, and why.
    Unreadable(String),
}

/// The base names compose looks for, in its order, and the override files it merges in.
const DEFAULTS: &[&str] = &[
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];
const OVERRIDES: &[&str] = &[
    "compose.override.yaml",
    "compose.override.yml",
    "docker-compose.override.yaml",
    "docker-compose.override.yml",
];

/// Compose's own options before the subcommand that take a value, and those that take none.
const VALUES: &[&str] = &[
    "-p",
    "--project-name",
    "--profile",
    "--env-file",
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

/// The compose commands in `tokens` that start services, in order.
pub(in crate::inputs::steps) fn composes(tokens: &[String]) -> Vec<Compose> {
    let named = tokens.iter().any(|token| token.contains("COMPOSE_FILE"));
    tokens
        .split(|token| SEPARATORS.contains(&token.as_str()))
        .filter_map(|command| compose_in(&without_redirections(command)))
        .map(|found| match found {
            Compose::Files(_) if named => Compose::Unreadable(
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
        match program {
            "docker-compose" | "podman-compose" => return options(program, args),
            "docker" | "podman" => {
                let mut at = 0;
                while let Some(arg) = args.get(at) {
                    if GLOBAL_FLAGS.contains(arg) || (arg.starts_with('-') && arg.contains('=')) {
                        at += 1;
                    } else if GLOBAL_VALUES.contains(arg) {
                        at += 2;
                    } else {
                        break;
                    }
                }
                if args.get(at) == Some(&"compose") {
                    return options(&format!("{program} compose"), &args[at + 1..]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Compose's options, then its subcommand: `run`, `up` and `create` start services.
fn options(program: &str, args: &[&str]) -> Option<Compose> {
    let mut files = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index).copied() {
        index += 1;
        if !arg.starts_with('-') {
            return matches!(arg, "run" | "up" | "create").then(|| Compose::Files(files));
        }
        let file = if arg == "-f" || arg == "--file" {
            index += 1;
            args.get(index - 1).copied()
        } else if let Some(file) = arg.strip_prefix("--file=") {
            Some(file)
        } else if let Some(file) = arg.strip_prefix("-f").filter(|_| !arg.starts_with("--")) {
            Some(file.strip_prefix('=').unwrap_or(file))
        } else if arg == "--project-directory" || arg.starts_with("--project-directory=") {
            return Some(Compose::Unreadable(format!(
                "`{program} --project-directory`, which moves where compose reads its files from"
            )));
        } else if VALUES.contains(&arg) {
            index += 1;
            continue;
        } else if FLAGS.contains(&arg) || (arg.starts_with("--") && arg.contains('=')) {
            continue;
        } else {
            // An option cigen doesn't know may take a value it would read as the subcommand.
            return Some(Compose::Unreadable(format!(
                "`{program} {arg}`, an option cigen doesn't know before what may start services"
            )));
        };
        match file {
            Some(file) if !file.is_empty() && !file.contains(['$', '`', '*', '?', '~']) => {
                files.push(file.to_string());
            }
            _ => {
                return Some(Compose::Unreadable(format!(
                    "`{program} -f {}`, a compose file cigen can't place",
                    file.unwrap_or_default()
                )));
            }
        }
    }
    None
}

/// The compose files compose reads from `dir` with no `-f`: the first default name it finds there
/// or in a folder above, with the override files beside it.
fn defaults(root: &Path, dir: &str) -> anyhow::Result<Vec<String>> {
    let mut at = Some(dir.to_string());
    while let Some(dir) = at {
        let join = |name: &str| match dir.as_str() {
            "" => name.to_string(),
            dir => format!("{dir}/{name}"),
        };
        for name in DEFAULTS {
            if crate::tree::is_file(root, Path::new(&join(name)))? {
                let mut found = vec![join(name)];
                for name in OVERRIDES {
                    if crate::tree::is_file(root, Path::new(&join(name)))? {
                        found.push(join(name));
                    }
                }
                return Ok(found);
            }
        }
        at = (!dir.is_empty()).then(|| {
            dir.rsplit_once('/')
                .map_or(String::new(), |(up, _)| up.to_string())
        });
    }
    Ok(Vec::new())
}

mod services;

impl Walk<'_> {
    /// The compose files each compose command in the script's words reads, from each directory
    /// in `dirs` the script may be in, and every project file their services are given.
    pub(in crate::inputs::steps) fn docker_composes(
        &mut self,
        tokens: &[String],
        dirs: &BTreeSet<String>,
    ) {
        let Some(root) = self.root else {
            return;
        };
        for compose in composes(tokens) {
            let written = match compose {
                Compose::Unreadable(why) => {
                    self.unplaced.insert(why);
                    continue;
                }
                Compose::Files(files) => files,
            };
            for dir in dirs {
                let files = if written.is_empty() {
                    match defaults(root, dir) {
                        Ok(files) => files,
                        Err(error) => {
                            self.unplaced
                                .insert(format!("a compose file from `{dir}`: {error}"));
                            continue;
                        }
                    }
                } else {
                    written
                        .iter()
                        .flat_map(|file| resolve_each(dir, file))
                        .collect()
                };
                if files.is_empty() || (!written.is_empty() && files.len() < written.len()) {
                    self.unplaced.insert(format!(
                        "a compose file cigen can't find from `{}`",
                        if dir.is_empty() { "." } else { dir }
                    ));
                    continue;
                }
                // Compose resolves relative paths from the project directory, the first file's.
                let project = files[0]
                    .rsplit_once('/')
                    .map_or("", |(dir, _)| dir)
                    .to_string();
                for file in &files {
                    self.compose_file(root, file, &project);
                }
            }
        }
    }

    /// Compose file `file`, and every project file it gives a service, from folder `project`.
    fn compose_file(&mut self, root: &Path, file: &str, project: &str) {
        let text = match crate::tree::read_to_string(root, Path::new(file)) {
            Ok(Some(text)) => text,
            Ok(None) => {
                self.unplaced
                    .insert(format!("`{file}`, a compose file cigen can't find"));
                return;
            }
            Err(error) => {
                self.unplaced.insert(format!("`{file}`: {error}"));
                return;
            }
        };
        let counted = self
            .submodule_holding(file)
            .unwrap_or_else(|| file.to_string());
        self.files.insert(counted);
        let document: Value = match serde_yaml::from_str(&text) {
            Ok(document) => document,
            Err(error) => {
                self.unplaced.insert(format!(
                    "`{file}`, a compose file cigen can't parse: {error}"
                ));
                return;
            }
        };
        let sources = match services::sources(&document) {
            Ok(sources) => sources,
            Err(why) => {
                self.unplaced.insert(format!("`{file}`: {why}"));
                return;
            }
        };
        // Compose reads a relative source from the project directory; an absolute or home one
        // is placed as `docker run`'s are.
        let from = BTreeSet::from([project.to_string()]);
        for source in sources {
            self.mount_source(&source, &from);
        }
    }
}

#[cfg(test)]
mod tests;
