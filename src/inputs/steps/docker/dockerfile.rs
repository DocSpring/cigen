//! The images a Dockerfile pulls (#808): each `FROM`, `COPY --from` and `RUN --mount=…,from=`
//! that names an image rather than an earlier stage. A build pulls a tag it doesn't have, so
//! `FROM ci:latest` runs whatever the tag points to when the job runs: the job's hash covers
//! the digest the registry gives for it, as it covers a `docker run`'s (`runs.rs`).
//!
//! A reference with a variable (`FROM ${BASE}`) is read only from a global `ARG` (one before the
//! first `FROM`): the value the build passes with `--build-arg`, when cigen sees all of it, or
//! else the `ARG`'s own default. An `ARG` with no default, a `--build-arg` from the environment
//! and any other expansion make the reference one cigen can't see, so the job always runs.
//!
//! Instructions are read after joining continued lines and leaving out comments and heredoc
//! bodies (`RUN <<EOF`), so a heredoc line that starts with `FROM` isn't one.

use super::runs::RunImage;
use crate::inputs::paths::UNREADABLE;
use std::collections::{BTreeMap, BTreeSet};

/// What a build passes its Dockerfile besides the context.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(in crate::inputs::steps) struct BuildArgs {
    /// Its `--build-arg`s: each name with its value, or `None` for one taken from the
    /// environment (`--build-arg NAME`).
    pub args: BTreeMap<String, Option<String>>,
    /// Its named contexts (`--build-context`, the action's `build-contexts`, compose's
    /// `additional_contexts`): each name with its value as written. A `FROM` or `--from` of the
    /// name reads the context in place of an image or a stage.
    pub contexts: BTreeMap<String, String>,
    /// The walk hashes each named context that is a project folder ([`is_folder`]) itself
    /// (`docker::named_contexts`, #835): [`images`] leaves those out.
    pub folders_hashed: bool,
    /// Why cigen can't read the build's arguments at all, if it can't.
    pub unreadable: Option<String>,
}

impl BuildArgs {
    /// Adds `NAME=value`, or `NAME` alone (from the environment).
    pub fn add_arg(&mut self, arg: &str) {
        match arg.split_once('=') {
            Some((name, value)) => self
                .args
                .insert(name.trim().to_string(), Some(value.to_string())),
            None => self.args.insert(arg.trim().to_string(), None),
        };
    }

    /// Adds `name=value`, a named context; one without `=` is a build cigen can't read.
    pub fn add_context(&mut self, context: &str) {
        match context.split_once('=') {
            Some((name, value)) => {
                self.contexts
                    .insert(name.trim().to_string(), value.trim().to_string());
            }
            None => {
                self.unreadable = Some(format!(
                    "`{context}`, a named build context cigen can't read"
                ));
            }
        }
    }
}

/// Whether a named context's `value` is a local folder: no scheme (`docker-image://`,
/// `oci-layout://`, a URL), no Git remote and no `target:`. Whether it's in the project is the
/// walk's to find.
pub(in crate::inputs::steps) fn is_folder(value: &str) -> bool {
    !value.contains("://")
        && !value.starts_with("target:")
        && !value.starts_with("git@")
        && !value.ends_with(".git")
        && !value.contains('#')
}

/// The scheme of a named context that is an image (`docker-image://ci:latest`).
const IMAGE_CONTEXT: &str = "docker-image://";

/// The images `text`, a Dockerfile, pulls, in order, with what the build passes it (`args`).
/// BuildKit's `# syntax=` frontend is one: it parses the whole file.
pub(in crate::inputs::steps) fn images(text: &str, file: &str, args: &BuildArgs) -> Vec<RunImage> {
    let (syntax, instructions) = match instructions(text) {
        Ok(read) => read,
        Err(why) => return vec![RunImage::Unreadable(format!("`{file}`: {why}"))],
    };
    let mut found = Vec::new();
    if args.args.contains_key("BUILDKIT_SYNTAX") {
        found.push(RunImage::Unreadable(format!(
            "`BUILDKIT_SYNTAX`, a build argument that picks `{file}`'s frontend image, which cigen doesn't read"
        )));
    } else if let Some(syntax) = syntax {
        found.extend(pulled(literal(&syntax), file, &BTreeSet::new()));
    }
    // Each named context is read where the build is: an image is looked up, any other kind
    // (a folder, a Git URL, `target:`, an OCI layout) holds files cigen doesn't follow.
    for (name, value) in &args.contexts {
        match value.strip_prefix(IMAGE_CONTEXT) {
            Some(image) => found.extend(pulled(literal(image), file, &BTreeSet::new())),
            None if args.folders_hashed && is_folder(value) => {}
            None => found.push(RunImage::Unreadable(format!(
                "`{name}={value}`, a named build context cigen doesn't follow"
            ))),
        }
    }
    // A `FROM` or `--from` of a context's name reads the context, not an image or a stage.
    let named = |reference: &str| args.contexts.contains_key(reference);
    let mut globals: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut stages: BTreeSet<String> = BTreeSet::new();
    let mut seen_from = false;
    for (keyword, rest) in instructions {
        let words = words(&rest);
        match keyword.as_str() {
            "ARG" if !seen_from => {
                for word in &words {
                    let (name, default) = match word.split_once('=') {
                        Some((name, value)) => (name, Some(unquote(value))),
                        None => (word.as_str(), None),
                    };
                    globals.insert(name.to_string(), default);
                }
            }
            "FROM" => {
                seen_from = true;
                let mut positional = words.iter().filter(|word| !word.starts_with("--"));
                let Some(image) = positional.next() else {
                    found.push(RunImage::Unreadable(format!(
                        "`{file}` has a `FROM` with no image"
                    )));
                    continue;
                };
                let expanded = expand(image, &globals, &args.args)
                    .map(|image| if named(&image) { String::new() } else { image });
                if let Some(name) = (positional.next())
                    .filter(|word| word.eq_ignore_ascii_case("as"))
                    .and(positional.next())
                {
                    // The stage's name, after reading its image: `FROM base AS base` pulls.
                    found.extend(pulled(expanded, file, &stages));
                    stages.insert(name.to_ascii_lowercase());
                } else {
                    found.extend(pulled(expanded, file, &stages));
                }
            }
            "COPY" | "ADD" => {
                for word in &words {
                    if let Some(from) = word.strip_prefix("--from=")
                        && !named(&unquote(from))
                    {
                        found.extend(pulled(literal(from), file, &stages));
                    }
                }
            }
            "RUN" => {
                for word in &words {
                    let Some(mount) = word.strip_prefix("--mount=") else {
                        continue;
                    };
                    for field in mount.split(',') {
                        if let Some(from) = field.strip_prefix("from=")
                            && !named(&unquote(from))
                        {
                            found.extend(pulled(literal(from), file, &stages));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// A reference after expansion: the reference, or why cigen can't see it.
type Expanded = Result<String, String>;

/// `word` as written, which must hold no variable.
fn literal(word: &str) -> Expanded {
    let word = unquote(word);
    if word.contains('$') {
        return Err(format!("`{word}`"));
    }
    Ok(word)
}

/// The image `reference` pulls, if any: none for `scratch`, an earlier stage or a stage's
/// number (`COPY --from=0`).
fn pulled(reference: Expanded, file: &str, stages: &BTreeSet<String>) -> Option<RunImage> {
    match reference {
        Err(written) => Some(RunImage::Unreadable(format!(
            "{written} in `{file}`, an image a build pulls by a reference cigen can't see"
        ))),
        Ok(reference) => {
            let lower = reference.to_ascii_lowercase();
            // An empty reference is a named context's, which is read with the build's contexts.
            let local = reference.is_empty()
                || lower == "scratch"
                || stages.contains(&lower)
                || (!reference.is_empty() && reference.chars().all(|c| c.is_ascii_digit()));
            (!local).then_some(RunImage::Reference(reference))
        }
    }
}

/// `word` with `$NAME` and `${NAME}` filled in from the global `ARG`s and the build's
/// `--build-arg`s, or why it can't be.
fn expand(
    word: &str,
    globals: &BTreeMap<String, Option<String>>,
    args: &BTreeMap<String, Option<String>>,
) -> Expanded {
    let word = unquote(word);
    let mut out = String::new();
    let mut rest = word.as_str();
    while let Some(start) = rest.find('$') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let (name, tail) = match after.strip_prefix('{') {
            Some(inner) => match inner.find('}') {
                Some(end) => (&inner[..end], &inner[end + 1..]),
                None => return Err(format!("`{word}`")),
            },
            None => {
                let end = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
        };
        let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !plain || !globals.contains_key(name) {
            return Err(format!("`{word}`"));
        }
        let value = match args.get(name) {
            Some(Some(value)) => value.clone(),
            Some(None) => return Err(format!("`{word}`, with `{name}` from the environment,")),
            None => match &globals[name] {
                Some(value) => value.clone(),
                None => return Err(format!("`{word}`, whose `ARG {name}` has no default,")),
            },
        };
        if value.contains(['$', '`', UNREADABLE]) {
            return Err(format!("`{word}`"));
        }
        out.push_str(&value);
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}

/// `value` without one pair of surrounding quotes.
fn unquote(value: &str) -> String {
    let quoted = value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')));
    match quoted {
        true => value[1..value.len() - 1].to_string(),
        false => value.to_string(),
    }
}

/// An instruction's arguments as words: split on whitespace, with quotes holding words together.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    for c in text.chars() {
        match quote {
            Some(q) if c == q => {
                quote = None;
                word.push(c);
            }
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
                word.push(c);
            }
            None if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// The `# syntax=` directive of `text`, if any, and each instruction, as its keyword in upper
/// case and the rest of its (joined) line.
type Read = (Option<String>, Vec<(String, String)>);

fn instructions(text: &str) -> Result<Read, String> {
    let mut escape = '\\';
    let mut syntax = None;
    let mut lines = text.lines().peekable();
    // Parser directives: comments of the form `# name=value` before anything else.
    while let Some(line) = lines.peek() {
        let Some(directive) = line.trim().strip_prefix('#') else {
            break;
        };
        let Some((name, value)) = directive.split_once('=') else {
            break;
        };
        if name.trim().eq_ignore_ascii_case("syntax") {
            syntax = Some(value.trim().to_string());
        } else if name.trim().eq_ignore_ascii_case("escape") {
            escape = match value.trim() {
                "`" => '`',
                "\\" => '\\',
                other => {
                    return Err(format!(
                        "an `escape` directive cigen doesn't read (`{other}`)"
                    ));
                }
            };
        }
        lines.next();
    }
    let mut found = Vec::new();
    let mut heredocs: Vec<(String, bool)> = Vec::new();
    let mut current = String::new();
    for line in lines {
        if let Some((end, dashed)) = heredocs.first() {
            let body = if *dashed {
                line.trim_start_matches('\t')
            } else {
                line
            };
            if body == end {
                heredocs.remove(0);
            }
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') {
            continue;
        }
        if trimmed.is_empty() && current.is_empty() {
            continue;
        }
        let continued = line.trim_end().ends_with(escape);
        let text = match continued {
            true => line.trim_end().strip_suffix(escape).unwrap_or(line),
            false => line,
        };
        current.push_str(text);
        current.push(' ');
        if continued {
            continue;
        }
        let joined = std::mem::take(&mut current);
        let joined = joined.trim();
        let (keyword, rest) = joined
            .split_once(char::is_whitespace)
            .unwrap_or((joined, ""));
        heredocs = heredoc_ends(rest);
        found.push((keyword.to_ascii_uppercase(), rest.trim().to_string()));
    }
    Ok((syntax, found))
}

/// The words that end each heredoc `text` opens (`<<EOF`, `<<-"EOF"`), in order, each with
/// whether its body's leading tabs are dropped.
fn heredoc_ends(text: &str) -> Vec<(String, bool)> {
    let mut ends = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<<") {
        let mut after = &rest[start + 2..];
        let dashed = after.starts_with('-');
        if dashed {
            after = &after[1..];
        }
        let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'');
        if let Some(q) = quote {
            after = &after[1..];
            let end = after.find(q).unwrap_or(after.len());
            ends.push((after[..end].to_string(), dashed));
            rest = &after[end..];
            continue;
        }
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        if end > 0 {
            ends.push((after[..end].to_string(), dashed));
        }
        rest = &after[end..];
    }
    ends
}

mod narrow;
pub(in crate::inputs::steps) use narrow::copied_from;

#[cfg(test)]
mod tests;
