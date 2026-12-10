//! Project folders a container gets (#619): `docker run` or `podman run` (and `create`,
//! `container run|create`) with a bind mount of part of the project (`-v "$GITHUB_WORKSPACE:/w"`,
//! `-v ./app:/w`, `--mount type=bind,source=.,target=/w`) runs whatever the container finds there,
//! scripts cigen otherwise never reads. So every file under a mounted project folder is an input,
//! as a build context's are, and a mount whose source cigen can't place, or that may hold the
//! checkout (`/`, a home folder, a runner's work folder: `place`), makes the job always run.
//!
//! The run's options end at the image (or `--`): a `-v` after it is the container's own
//! command's (`cargo test -v`). An option cigen doesn't know takes the next word as its value,
//! unless that word starts with `-`, so a flag it doesn't know can't hide a mount after it.
//! Named and anonymous volumes and tmpfs hold nothing of the commit's.

use super::super::Walk;
use super::parse::{GLOBAL_FLAGS, GLOBAL_VALUES, without_redirections};
use crate::inputs::paths::{ROOT, SEPARATORS, resolve_dir_each};
use place::{Place, place};
use std::collections::BTreeSet;
use std::path::Path;

mod place;

/// One mount source a container is started with.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs::steps) enum Mount {
    /// A bind mount's source as written, for [`place`] to place.
    Source(String),
    /// A mount cigen can't read, and why.
    Unreadable(String),
}

/// A run's options that take no value, and the short ones that may stand together (`-dit`).
const RUN_FLAGS: &[&str] = &[
    "--rm",
    "--detach",
    "--interactive",
    "--tty",
    "--privileged",
    "--init",
    "--read-only",
    "--publish-all",
    "--no-healthcheck",
    "--oom-kill-disable",
    "--quiet",
    "--help",
    "--disable-content-trust",
    "--replace",
    "--rmi",
];
const SHORT_FLAGS: &str = "ditPq";

/// The project mounts of every container `tokens` start, in order.
pub(in crate::inputs::steps) fn mounts(tokens: &[String]) -> Vec<Mount> {
    tokens
        .split(|token| SEPARATORS.contains(&token.as_str()))
        .flat_map(|command| mounts_in(&without_redirections(command)))
        .collect()
}

/// The mounts of the container a command starts, wherever `docker` or `podman` stands in it.
fn mounts_in(words: &[&str]) -> Vec<Mount> {
    for (index, word) in words.iter().enumerate() {
        let program = word.rsplit('/').next().unwrap_or(word);
        if matches!(program, "docker" | "podman")
            && let Some(args) = run_args(&words[index + 1..])
        {
            return read_mounts(program, args);
        }
    }
    Vec::new()
}

/// The words after `run` or `create` (or `container run|create`), past the global options.
fn run_args<'a>(args: &'a [&'a str]) -> Option<&'a [&'a str]> {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if !arg.starts_with('-') {
            break;
        }
        // An option cigen doesn't know: look for the subcommand among the words anyway.
        index += if GLOBAL_VALUES.contains(arg) && !GLOBAL_FLAGS.contains(arg) {
            2
        } else {
            1
        };
    }
    match args.get(index..).unwrap_or_default() {
        ["run" | "create", tail @ ..] | ["container", "run" | "create", tail @ ..] => Some(tail),
        _ => None,
    }
}

/// Each mount source among a run's options, up to the image.
fn read_mounts(program: &str, args: &[&str]) -> Vec<Mount> {
    let mut found = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index).copied() {
        index += 1;
        if arg == "--" || !arg.starts_with('-') || arg == "-" {
            // The image: what follows is the container's own command.
            break;
        }
        let next = args.get(index).copied();
        // An option's value, read with `read`; a missing one can't be placed.
        let mut value = |found: &mut Vec<Mount>, read: fn(&str) -> Option<Mount>| match next {
            Some(value) => {
                index += 1;
                found.extend(read(value));
            }
            None => found.push(Mount::Unreadable(format!(
                "`{program} run {arg}` with no value"
            ))),
        };
        if arg == "--volumes-from" || arg.starts_with("--volumes-from=") {
            found.push(Mount::Unreadable(format!(
                "`{program} run --volumes-from`, another container's mounts, which cigen can't see"
            )));
        } else if arg == "--volume" {
            value(&mut found, volume);
        } else if let Some(spec) = arg.strip_prefix("--volume=") {
            found.extend(volume(spec));
        } else if arg == "--mount" {
            value(&mut found, mount);
        } else if let Some(spec) = arg.strip_prefix("--mount=") {
            found.extend(mount(spec));
        } else if RUN_FLAGS.contains(&arg) || (arg.starts_with("--") && arg.contains('=')) {
        } else if arg.starts_with("--") {
            // An option that takes a value, unless the next word is an option itself.
            if next.is_some_and(|next| !next.starts_with('-')) {
                index += 1;
            }
        } else {
            // Short options, alone or together: `-v spec`, `-vspec`, `-v=spec`, `-itv spec`.
            let letters = &arg[1..];
            match letters.find(|c: char| !SHORT_FLAGS.contains(c)) {
                None => {}
                Some(at) if letters[at..].starts_with('v') => {
                    let spec = &letters[at + 1..];
                    match spec.strip_prefix('=').unwrap_or(spec) {
                        "" => value(&mut found, volume),
                        spec => found.extend(volume(spec)),
                    }
                }
                // Another letter takes the rest of the word, or the next one, as its value.
                Some(at) if at + 1 == letters.len() => {
                    if next.is_some_and(|next| !next.starts_with('-')) {
                        index += 1;
                    }
                }
                Some(_) => {}
            }
        }
    }
    found
}

/// `-v source:target[:options]`: the source, unless it's a named or anonymous volume.
fn volume(spec: &str) -> Option<Mount> {
    // The root's own spelling holds colons.
    let (rooted, rest) = match spec.strip_prefix(ROOT) {
        Some(rest) => (true, rest),
        None => (false, spec),
    };
    // A Windows drive's own colon (`D:\a\r\r:/w`, `C:/:/h`) is part of the source.
    let drive = !rooted && {
        let bytes = rest.as_bytes();
        bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':')
            && matches!(bytes.get(2), Some(b'\\' | b'/'))
    };
    let split = if drive {
        rest[2..].find(':').map(|at| (&rest[..at + 2], ()))
    } else {
        rest.split_once(':').map(|(source, _)| (source, ()))
    };
    let source = match split {
        Some((source, ())) => source,
        // A drive path with no target is still a source cigen must place.
        None if drive => rest,
        // Only a target: an anonymous volume, unless the root is all it names.
        None if rooted => "",
        None => return None,
    };
    let source = if rooted {
        format!("{ROOT}{source}")
    } else {
        source.to_string()
    };
    // A name with no `/` that isn't a path or an expansion is a named volume, as Docker reads it.
    let named = !drive
        && !source.contains(['/', '$', '`', '~', crate::inputs::paths::UNREADABLE])
        && !source.starts_with('.');
    if named && !source.is_empty() {
        return None;
    }
    Some(Mount::Source(source))
}

/// `--mount type=bind,source=…,target=…`: a bind mount's source; a volume or tmpfs holds none.
fn mount(spec: &str) -> Option<Mount> {
    let mut bind = false;
    let mut source = None;
    for field in spec.split(',') {
        let (key, value) = field.split_once('=').unwrap_or((field, ""));
        match key.trim() {
            "type" => bind = value == "bind",
            "source" | "src" => source = Some(value),
            _ => {}
        }
    }
    if !bind {
        return None;
    }
    Some(match source {
        Some(source) => Mount::Source(source.to_string()),
        None => Mount::Unreadable(format!("`--mount {spec}`, a bind mount with no source")),
    })
}

impl Walk<'_> {
    /// Every file under each project folder a container in the script's words is given, from
    /// each directory in `dirs` the script may be in.
    pub(in crate::inputs::steps) fn docker_mounts(
        &mut self,
        tokens: &[String],
        dirs: &BTreeSet<String>,
    ) {
        let tokens = self.with_substitutions(tokens);
        for found in mounts(&tokens) {
            let source = match found {
                Mount::Unreadable(why) => {
                    self.unplaced.insert(why);
                    continue;
                }
                Mount::Source(source) => match place(&source, &self.rules) {
                    Place::Project(path) => path,
                    Place::Outside => continue,
                    Place::Unknown(why) => {
                        self.unplaced.insert(why);
                        continue;
                    }
                },
            };
            let paths: BTreeSet<String> = dirs
                .iter()
                .flat_map(|dir| resolve_dir_each(dir, &source))
                .collect();
            if paths.is_empty() {
                self.unplaced.insert(format!(
                    "`{source}`, a container mount that climbs out of the project"
                ));
                continue;
            }
            let Some(root) = self.root else {
                continue;
            };
            // A committed link the mount goes through leads where Docker mounts from: out of the
            // project, it may hold the checkout (`up -> ..`); a `..` after one climbs from where
            // it leads.
            let made = BTreeSet::new();
            if dirs
                .iter()
                .any(|dir| crate::inputs::paths::pops_a_link(root, dir, &source, &made))
            {
                self.unplaced.insert(format!(
                    "`{source}`, a container mount with a `..` after a symbolic link"
                ));
                continue;
            }
            if let Some(link) = paths
                .iter()
                .find_map(|path| super::super::links_out::link_out_of(root, path))
            {
                self.unplaced.insert(format!(
                    "`{source}`, a container mount through `{link}`, a symbolic link out of the project"
                ));
                continue;
            }
            // A folder or file the commit doesn't have was made by an earlier step, from what
            // the job's inputs hold; one it has counts whole.
            for path in paths {
                match crate::tree::files_under(root, Path::new(&path)) {
                    Ok(files) => {
                        for file in files {
                            let file = crate::pathspec::slash(&file);
                            let counted = self.submodule_holding(&file).unwrap_or(file);
                            self.files.insert(counted);
                        }
                    }
                    Err(error) => {
                        self.unplaced.insert(format!("`{path}`: {error}"));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
