//! The files a Ruby or shell script loads (#631): `require_relative "lib/format"`,
//! `load File.expand_path("tasks.rb", __dir__)`, `. "$(dirname "$0")/lib.sh"`, `source
//! scripts/env.sh`. A job hashes the scripts its steps name and the files its inputs list, but
//! before this not the helpers those load, so an edit to `tools/lib/format.rb` left a job that
//! runs `ruby tools/report.rb` skipping.
//!
//! Like `compiled_in`, this only ever adds inputs. Each form is read when its path is a literal
//! cigen can resolve without running anything; anything else (a computed path, `require` through
//! the load path, a gem, a path outside the project, a variable cigen didn't see assigned) adds
//! nothing, as before. Where the shell or Ruby could look in more than one place (a relative
//! `source` resolves from the working directory, which a script may run anywhere), every place
//! that has the file counts: an extra input costs a rerun, a missing one a false skip.

mod ruby;
mod shell;
#[cfg(test)]
mod tests;

/// The language a file is read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Ruby,
    Shell,
}

/// Whether cigen reads `path` to find what it loads: by its extension, or, for a file with none
/// (`bin/setup`, `scripts/ci/check`), possibly, once its `#!` line is known (`language`).
pub fn may_load(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some(("", _)) | None => true,
        Some((_, extension)) => by_extension(extension).is_some(),
    }
}

fn by_extension(extension: &str) -> Option<Language> {
    match extension {
        "rb" | "rake" => Some(Language::Ruby),
        "sh" | "bash" => Some(Language::Shell),
        _ => None,
    }
}

/// The language of the file at `path` with contents `text`: by extension, or by its `#!` line
/// (`#!/usr/bin/env ruby`, `#!/bin/sh -eu`, `#!/usr/bin/env -S bash -e`).
pub fn language(path: &str, text: &str) -> Option<Language> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if let Some((stem, extension)) = name.rsplit_once('.')
        && !stem.is_empty()
    {
        return by_extension(extension);
    }
    let first = text.lines().next()?.strip_prefix("#!")?;
    let mut words = first.split_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        program = words.find(|word| !word.starts_with('-'))?;
    }
    match program {
        "ruby" => Some(Language::Ruby),
        "sh" | "bash" | "dash" | "zsh" | "ksh" => Some(Language::Shell),
        _ => None,
    }
}

/// What a file loads: the paths it may load, each relative to the project root (`/`-separated,
/// starting `../` when it climbs out of the project into the repository round it), and the loads
/// that can only name a project file but whose path cigen can't work out (`require_relative`
/// with interpolation or a variable), each described for the job's hash to be a value used once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Loads {
    pub paths: Vec<String>,
    pub unresolved: Vec<String>,
    /// The paths among `paths` found from the working directory, as written: the hasher also
    /// joins each with the job's own working directories
    pub cwd: Vec<String>,
}

/// What `text`, the file at `source` (relative to the project root, `/`-separated), may load.
/// `entry` is the directory of the script whose run reached `source` through other loads, if it
/// differs: in a sourced shell file `$0` is still that script. Each path is one the caller checks
/// the checkout for; one that isn't a file adds nothing.
pub fn loads(source: &str, text: &str, language: Language, entry: Option<&str>) -> Loads {
    let dir = parent(source);
    let mut found = match language {
        Language::Ruby => ruby::loads(source, dir, text),
        Language::Shell => shell::loads(dir, text, entry),
    };
    found.paths.sort();
    found.paths.dedup();
    found.unresolved.sort();
    found.unresolved.dedup();
    found.cwd.sort();
    found.cwd.dedup();
    found
}

/// The directory of a project path (`""` at the root).
pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// `path` from the directory `base` (relative to the project root), as a project path: `None`
/// when it's empty or absolute. One that climbs out of the project starts with `../`; the caller
/// hashes it only when it's still inside the repository.
pub fn join(base: &str, path: &str) -> Option<String> {
    if path.is_empty() || path.starts_with('/') || std::path::Path::new(path).is_absolute() {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `path` as a path from the working directory a script in `dir` may run in: the project root,
/// where CI runs, or any directory between it and `dir` (a step's `working-directory` is almost
/// always one of them). Each counts: an extra input costs a rerun, a missing one a false skip.
fn from_working_directory(dir: &str, path: &str) -> Vec<String> {
    let mut found: Vec<String> = join("", path).into_iter().collect();
    let mut at = String::new();
    for part in dir.split('/').filter(|part| !part.is_empty()) {
        if !at.is_empty() {
            at.push('/');
        }
        at.push_str(part);
        found.extend(join(&at, path));
    }
    found
}
