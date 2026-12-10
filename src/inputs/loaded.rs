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

/// The project paths `text`, the file at `source` (relative to the project root, `/`-separated),
/// may load. `entry` is the directory of the script whose run reached `source` through other
/// loads, if it differs: in a sourced shell file `$0` is still that script. Each is a path the
/// caller checks the checkout for; one that isn't a file adds nothing.
pub fn loads(source: &str, text: &str, language: Language, entry: Option<&str>) -> Vec<String> {
    let dir = parent(source);
    let mut found = match language {
        Language::Ruby => ruby::loads(source, dir, text),
        Language::Shell => shell::loads(dir, text, entry),
    };
    found.sort();
    found.dedup();
    found
}

/// The directory of a project path (`""` at the root).
pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// `path` from the directory `base` (relative to the project root), as a project path, or `None`
/// when it's absolute or climbs out of the project.
pub fn join(base: &str, path: &str) -> Option<String> {
    if path.is_empty() || path.starts_with('/') || std::path::Path::new(path).is_absolute() {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
