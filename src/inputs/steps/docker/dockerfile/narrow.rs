//! The paths a Dockerfile copies from a named build context (#835): `COPY --from=lib Cargo.toml
//! /lib/` reads only `lib/Cargo.toml`, so a change elsewhere in `lib` needn't rerun the job.
//!
//! Narrowing takes inputs out of the hash, so it's done only when every mention of the context's
//! name is placed. The raw text is checked first: each word of it that is the name, in any case
//! and in comments too, must stand in a `COPY` or `ADD` whose `--from=` is the name, whose only
//! other flags are `--chown`, `--chmod` and `--link`, and whose sources are literal paths inside
//! the context (no variable, glob, heredoc, `.`, `/` or `..`). A `FROM <name>`, a `--mount`
//! `from=`, an `ARG` value or any other mention leaves the whole context hashed. So does a
//! `# syntax=` frontend other than `docker/dockerfile`, which may read `COPY` its own way, and a
//! `FROM`, `--from` or `from=` built from a variable, which a build argument may make the name.

use super::{instructions, unquote, words};

/// Flags a narrowed `COPY` or `ADD` may have besides `--from`: none of them changes which files
/// it reads.
const KNOWN_FLAGS: &[&str] = &["--chown", "--chmod", "--link"];

/// The paths inside the context `name` that the Dockerfile `text` copies from it, each relative
/// to the context, or `None` when cigen can't place every use of the name.
pub(in crate::inputs::steps) fn copied_from(text: &str, name: &str) -> Option<Vec<String>> {
    let (syntax, instructions) = instructions(text).ok()?;
    if let Some(syntax) = syntax
        && !standard_frontend(&syntax)
    {
        return None;
    }
    let mut placed = 0;
    let mut sources = Vec::new();
    for (keyword, rest) in &instructions {
        if computed_source(keyword, rest) {
            return None;
        }
        if !matches!(keyword.as_str(), "COPY" | "ADD") {
            continue;
        }
        let words = words(rest);
        let from = words.iter().find_map(|word| word.strip_prefix("--from="));
        if !from.is_some_and(|from| unquote(from).eq_ignore_ascii_case(name)) {
            continue;
        }
        sources.extend(copy_sources(&words)?);
        placed += mentions(rest, name);
    }
    (placed > 0 && placed == mentions(text, name)).then_some(sources)
}

/// Whether the instruction `keyword` `rest` reads an image, stage or context whose name is built
/// from a variable: `FROM $BASE`, `COPY --from=$SRC`, `RUN --mount=from=$SRC`.
fn computed_source(keyword: &str, rest: &str) -> bool {
    let words = words(rest);
    if keyword == "FROM" {
        return (words.iter())
            .find(|word| !word.starts_with("--"))
            .is_some_and(|image| image.contains('$'));
    }
    words
        .iter()
        .take_while(|word| word.starts_with("--"))
        .any(|flag| {
            let lower = flag.to_ascii_lowercase();
            (lower.starts_with("--from=") || lower.contains("from=")) && flag.contains('$')
        })
}

/// Whether `syntax`, a `# syntax=` image, is Docker's own Dockerfile frontend at any tag.
fn standard_frontend(syntax: &str) -> bool {
    let image = syntax.split(['@', ':']).next().unwrap_or(syntax);
    matches!(image, "docker/dockerfile" | "docker.io/docker/dockerfile")
}

/// The sources of a `COPY --from=<name>` or `ADD --from=<name>` with `words`, as paths inside
/// the context, or `None` when one of its flags or sources isn't one cigen places.
fn copy_sources(words: &[String]) -> Option<Vec<String>> {
    let flags = words
        .iter()
        .take_while(|word| word.starts_with("--"))
        .count();
    for flag in &words[..flags] {
        let name = flag.split('=').next().unwrap_or(flag);
        if name != "--from" && !KNOWN_FLAGS.contains(&name) {
            return None;
        }
    }
    let paths = &words[flags..];
    // A JSON form, or no source before the destination.
    if paths.len() < 2 || paths[0].starts_with('[') {
        return None;
    }
    paths[..paths.len() - 1]
        .iter()
        .map(|source| source_path(source))
        .collect()
}

/// `source` as a path inside the context: literal, not the whole context, not climbing out.
fn source_path(source: &str) -> Option<String> {
    let source = unquote(source);
    if source.starts_with("<<")
        || source.contains(['$', '*', '?', '[', '\\'])
        || source.contains("://")
    {
        return None;
    }
    let parts: Vec<&str> = (source.split('/'))
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() || parts.contains(&"..") {
        return None;
    }
    Some(parts.join("/"))
}

/// How many words of `text` are `name`, in any case: a word is a run of letters, digits, `_`,
/// `.` and `-`, the characters a context's name may hold.
fn mentions(text: &str, name: &str) -> usize {
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    text.split(|c: char| !word(c))
        .filter(|part| part.eq_ignore_ascii_case(name))
        .count()
}

#[cfg(test)]
mod tests {
    use super::copied_from;

    #[test]
    fn literal_copies_from_the_context_narrow_it() {
        let text = "FROM rust:1\nCOPY --from=lib Cargo.toml /lib/Cargo.toml\nCOPY --from=lib --chown=1:1 --link ./crates/ /lib/crates/\nRUN make\n";
        assert_eq!(
            copied_from(text, "lib"),
            Some(vec!["Cargo.toml".to_string(), "crates".to_string()])
        );
        let directive = "# syntax=docker/dockerfile:1.7\nFROM rust:1\nCOPY --from=lib a b /x/\n";
        assert_eq!(
            copied_from(directive, "lib"),
            Some(vec!["a".to_string(), "b".to_string()])
        );
    }

    #[test]
    fn any_use_cigen_cant_place_keeps_the_whole_context() {
        for text in [
            // No copy from it at all.
            "FROM rust:1\nRUN make\n",
            "FROM lib\nCOPY --from=lib a /a\n",
            "FROM rust:1\nRUN --mount=from=lib,target=/l make\nCOPY --from=lib a /a\n",
            "FROM rust:1\nARG SRC=lib\nCOPY --from=lib a /a\n",
            "FROM rust:1 AS base\nCOPY --from=lib a /a\n# lib holds the crates\n",
            "FROM rust:1\nCOPY --from=lib --parents a /a\n",
            "FROM rust:1\nCOPY --from=lib --exclude=x a /a\n",
            "FROM rust:1\nADD --from=lib --checksum=sha256:00 a /a\n",
            "FROM rust:1\nCOPY --from=lib crates/*.toml /a/\n",
            "FROM rust:1\nCOPY --from=lib $SRC /a\n",
            "FROM rust:1\nCOPY --from=lib . /a\n",
            "FROM rust:1\nCOPY --from=lib / /a\n",
            "FROM rust:1\nCOPY --from=lib ../x /a\n",
            "FROM rust:1\nCOPY --from=lib [\"a\", \"/a\"]\n",
            "FROM rust:1\nCOPY --from=lib <<EOF /a\nx\nEOF\n",
            "# syntax=example/frontend:1\nFROM rust:1\nCOPY --from=lib a /a\n",
            "FROM rust:1\nCOPY --from lib a /a\n",
            "FROM rust:1\nCOPY --from=$SRC a /a\nCOPY --from=lib b /b\n",
            "FROM $BASE AS tools\nFROM rust:1\nCOPY --from=tools x /x\nCOPY --from=lib b /b\n",
            "FROM rust:1\nRUN --mount=from=${SRC} make\nCOPY --from=lib b /b\n",
        ] {
            assert_eq!(copied_from(text, "lib"), None, "{text}");
        }
    }
}
