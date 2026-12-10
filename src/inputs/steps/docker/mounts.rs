//! Project folders a container gets (#619): `docker run` or `podman run` (and `create`,
//! `container run|create`) with a bind mount of part of the project (`-v "$GITHUB_WORKSPACE:/w"`,
//! `-v ./app:/w`, `--mount type=bind,source=.,target=/w`) runs whatever the container finds there,
//! scripts cigen otherwise never reads. So every file under a mounted project folder is an input,
//! as a build context's are, and a mount whose source cigen can't place makes the job always run.
//!
//! Every word after the subcommand is read, the container's own command too: a word there that
//! looks like a mount can only add inputs or make the job run, never hide one. Named and anonymous
//! volumes, and folders outside the project (`/tmp`, `$RUNNER_TEMP`, `$HOME`), hold nothing of the
//! commit's.

use super::super::Walk;
use super::parse::{GLOBAL_FLAGS, GLOBAL_VALUES, without_redirections};
use crate::inputs::paths::{ROOT, SEPARATORS, UNREADABLE, resolve_dir_each};
use std::collections::BTreeSet;
use std::path::Path;

/// One mount source a container is started with.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::inputs::steps) enum Mount {
    /// A folder or file of the project, as written: relative, or from [`ROOT`].
    Project(String),
    /// A mount cigen can't place, and why.
    Unreadable(String),
}

/// The runner's folders outside the project, which a mount may name freely.
const OUTSIDE: &[&str] = &[
    "$RUNNER_TEMP",
    "${RUNNER_TEMP}",
    "$RUNNER_TOOL_CACHE",
    "${RUNNER_TOOL_CACHE}",
    "$HOME",
    "${HOME}",
    "~",
];

/// The step's own folder, spelled as the shell gives it.
const HERE: &[&str] = &["$PWD", "${PWD}", "$(pwd)", "`pwd`"];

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
        if GLOBAL_FLAGS.contains(arg) || arg.contains('=') {
            index += 1;
        } else if GLOBAL_VALUES.contains(arg) {
            index += 2;
        } else {
            // An option cigen doesn't know: look for the subcommand among the words anyway.
            index += 1;
        }
    }
    match args.get(index..).unwrap_or_default() {
        ["run" | "create", tail @ ..] | ["container", "run" | "create", tail @ ..] => Some(tail),
        _ => None,
    }
}

/// Each mount source among a run's words.
fn read_mounts(program: &str, args: &[&str]) -> Vec<Mount> {
    let mut found = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index).copied() {
        index += 1;
        let next = args.get(index).copied();
        let value =
            |found: &mut Vec<Mount>, index: &mut usize, read: fn(&str) -> Option<Mount>| match next
            {
                Some(value) => {
                    *index += 1;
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
            value(&mut found, &mut index, volume);
        } else if let Some(spec) = arg.strip_prefix("--volume=") {
            found.extend(volume(spec));
        } else if arg == "--mount" {
            value(&mut found, &mut index, mount);
        } else if let Some(spec) = arg.strip_prefix("--mount=") {
            found.extend(mount(spec));
        } else if arg.starts_with('-') && !arg.starts_with("--") && arg.contains('v') {
            // `-v`, `-v=spec`, `-vspec`, or `v` last among short flags (`-itv`).
            let (flags, spec) = arg[1..].split_once('v').unwrap_or_default();
            let flags_only = flags.chars().all(|c| c.is_ascii_alphabetic());
            match spec.strip_prefix('=').unwrap_or(spec) {
                "" if flags_only => value(&mut found, &mut index, volume),
                spec if flags.is_empty() => found.extend(volume(spec)),
                _ => {}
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
    let source = match rest.split_once(':') {
        Some((source, _)) => source,
        // Only a target: an anonymous volume, unless the root is all it names.
        None if rooted => "",
        None => return None,
    };
    let source = if rooted {
        format!("{ROOT}{source}")
    } else {
        source.to_string()
    };
    let named = !source.contains(['/', '$', '`', '~', UNREADABLE]) && !source.starts_with('.');
    if named && !source.is_empty() {
        return None;
    }
    place(&source)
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
    match source {
        Some(source) => place(source),
        None => Some(Mount::Unreadable(format!(
            "`--mount {spec}`, a bind mount with no source"
        ))),
    }
}

/// Where a mount's source is: in the project, outside it (`None`), or unknown.
fn place(source: &str) -> Option<Mount> {
    if source.starts_with(UNREADABLE) {
        return Some(Mount::Unreadable(
            source.trim_start_matches(UNREADABLE).to_string(),
        ));
    }
    if let Some(rest) = HERE.iter().find_map(|here| source.strip_prefix(here)) {
        return place(&format!(".{rest}"));
    }
    let outside = OUTSIDE.iter().any(|dir| {
        source
            .strip_prefix(dir)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }) || source
        .to_ascii_lowercase()
        .starts_with("${{ runner.temp }}");
    if outside || (source.starts_with('/') && !source.starts_with(ROOT)) {
        return None;
    }
    if source.contains(['$', '`', '*', '?', '[', '{', '~']) {
        return Some(Mount::Unreadable(format!(
            "`{source}`, a container mount cigen can't place"
        )));
    }
    Some(Mount::Project(source.to_string()))
}

impl Walk<'_> {
    /// Every file under each project folder a container in the script's words is given, from
    /// each directory in `dirs` the script may be in.
    pub(in crate::inputs::steps) fn docker_mounts(
        &mut self,
        tokens: &[String],
        dirs: &BTreeSet<String>,
    ) {
        for found in mounts(tokens) {
            let source = match found {
                Mount::Unreadable(why) => {
                    self.unplaced.insert(why);
                    continue;
                }
                Mount::Project(source) => source,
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
            // A folder or file the commit doesn't have was made by an earlier step, from what
            // the job's inputs hold; one it has counts whole.
            for path in paths {
                let listed = crate::tree::files_under(root, Path::new(&path));
                match listed {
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
