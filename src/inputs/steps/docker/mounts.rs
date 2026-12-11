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
use super::parse::without_redirections;
use crate::inputs::paths::{ROOT, SEPARATORS};
use std::collections::BTreeSet;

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
        .flat_map(|command| mounts_in(&without_redirections(command), stdin_file(command)))
        .collect()
}

/// The file a command's standard input is redirected from (`< ci/test.sh`, `<ci/test.sh`), if
/// any: not a here-document (`<<`) or a process substitution (`<(…)`).
fn stdin_file(command: &[String]) -> Option<&str> {
    let mut words = command.iter().map(String::as_str);
    while let Some(word) = words.next() {
        let operator = word.strip_prefix('0').unwrap_or(word);
        if operator == "<" {
            return words.next();
        }
        if let Some(file) = operator.strip_prefix('<')
            && !file.is_empty()
            && !file.starts_with(['<', '(', '&', '>'])
        {
            return Some(file);
        }
    }
    None
}

/// The mounts of the container a command starts, or the path it copies into one, wherever
/// `docker`, `podman` or `nerdctl` stands in it. `stdin` is the file its input comes from.
fn mounts_in(words: &[&str], stdin: Option<&str>) -> Vec<Mount> {
    for (index, word) in words.iter().enumerate() {
        let program = word.rsplit('/').next().unwrap_or(word);
        if !super::globals::is_tool(program) {
            continue;
        }
        let rest = &words[index + 1..];
        let args = match super::globals::after_globals(program, rest) {
            Ok(args) => args,
            // An option cigen doesn't know may hide the subcommand behind its value.
            Err(why) => {
                if rest
                    .iter()
                    .any(|word| matches!(*word, "run" | "create" | "cp"))
                {
                    return vec![Mount::Unreadable(why)];
                }
                continue;
            }
        };
        if let Some(args) = run_args(args) {
            return read_mounts(program, args);
        }
        if let Some(copied) = super::routes::copied_in(args, stdin) {
            return vec![copied];
        }
    }
    Vec::new()
}

/// The words after `run` or `create` (or `container run|create`), from the subcommand on.
fn run_args<'a>(args: &'a [&'a str]) -> Option<&'a [&'a str]> {
    match args {
        ["run" | "create", tail @ ..] | ["container", "run" | "create", tail @ ..] => Some(tail),
        _ => None,
    }
}

/// Each mount source among a run's options, up to the image.
pub(super) fn read_mounts(program: &str, args: &[&str]) -> Vec<Mount> {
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
pub(super) fn volume(spec: &str) -> Option<Mount> {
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
            match found {
                Mount::Unreadable(why) => {
                    self.unplaced.insert(why);
                }
                Mount::Source(source) => self.mount_source(&source, dirs),
            }
        }
    }
}

mod source;

#[cfg(test)]
mod tests;
