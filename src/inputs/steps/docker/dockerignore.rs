//! `.dockerignore` (#894): which files of a Docker build's context reach the build. cigen reads
//! a strict part of the format, as moby's `patternmatcher` reads it: plain paths with `*`, `?`
//! and `**` standing as a whole path segment, `#` comments and blank lines. A pattern excludes
//! the paths it matches and everything under them.
//!
//! Anything else is refused, and the build hashes its whole context, as it did before cigen read
//! the file: a `!` exception, a character class (`[…]`), a `\` escape, a `**` inside a segment
//! (`a**`), a `..`, a pattern that cleans to the context itself, and a `#` that isn't the
//! line's first character (`patternmatcher` reads ` #x` as the pattern `#x`). Hashing too much
//! only runs a job that could have skipped; reading a line as Docker doesn't could skip a job
//! whose build changed.

/// One segment of a pattern.
#[derive(Debug, Clone, PartialEq)]
enum Segment {
    /// `**`: any number of whole segments.
    AnyDirs,
    /// A segment with `*` (any run of characters but `/`) and `?` (one character but `/`).
    Glob(Vec<char>),
}

/// A `.dockerignore`'s patterns, each a sequence of segments.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ignore {
    patterns: Vec<Vec<Segment>>,
}

/// Reads a `.dockerignore`'s text, or says which line cigen doesn't read and why.
pub(super) fn parse(text: &str) -> Result<Ignore, String> {
    let mut patterns = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let raw = if index == 0 {
            raw.strip_prefix('\u{feff}').unwrap_or(raw)
        } else {
            raw
        };
        let refuse = |why: &str| Err(format!("line {}, `{}`: {why}", index + 1, raw.trim()));
        if raw.starts_with('#') {
            continue;
        }
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            return refuse("a `#` after spaces, which Docker reads as part of a pattern");
        }
        if line.starts_with('!') {
            return refuse("a `!` exception");
        }
        if line.contains(['[', ']']) {
            return refuse("a character class");
        }
        if line.contains('\\') {
            return refuse("a `\\` escape");
        }
        let mut segments = Vec::new();
        for part in line.split('/') {
            match part {
                // `filepath.Clean`: `a//b`, `./a`, `a/./b`, a leading or a trailing `/`.
                "" | "." => {}
                ".." => return refuse("a `..`"),
                "**" => segments.push(Segment::AnyDirs),
                part if part.contains("**") => {
                    return refuse("a `**` inside a path segment");
                }
                part => segments.push(Segment::Glob(part.chars().collect())),
            }
        }
        if segments.is_empty() {
            return refuse("a pattern naming the context itself");
        }
        patterns.push(segments);
    }
    Ok(Ignore { patterns })
}

impl Ignore {
    /// Whether the build leaves out `path` (relative to the context, `/`-separated): a pattern
    /// matches it or one of the directories holding it.
    pub(super) fn excludes(&self, path: &str) -> bool {
        let segments: Vec<&str> = path.split('/').collect();
        (1..=segments.len())
            .any(|end| (self.patterns.iter()).any(|pattern| matches(pattern, &segments[..end])))
    }
}

fn matches(pattern: &[Segment], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        // A trailing `**` (`a/**`) matches at least one segment: Docker's `^a/.*$` never matches
        // `a` itself.
        Some((Segment::AnyDirs, [])) => !path.is_empty(),
        Some((Segment::AnyDirs, rest)) => (0..=path.len()).any(|skip| matches(rest, &path[skip..])),
        Some((Segment::Glob(glob), rest)) => match path.split_first() {
            Some((first, more)) => {
                glob_matches(glob, &first.chars().collect::<Vec<_>>()) && matches(rest, more)
            }
            None => false,
        },
    }
}

/// `*` and `?` against one segment's characters.
fn glob_matches(glob: &[char], text: &[char]) -> bool {
    match glob.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|skip| glob_matches(rest, &text[skip..])),
        Some(('?', rest)) => !text.is_empty() && glob_matches(rest, &text[1..]),
        Some((c, rest)) => text.first() == Some(c) && glob_matches(rest, &text[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left_out(ignore: &str, path: &str) -> bool {
        parse(ignore).unwrap().excludes(path)
    }

    #[test]
    fn a_plain_path_leaves_out_it_and_everything_under_it() {
        assert!(left_out("docs\n", "docs"));
        assert!(left_out("docs\n", "docs/a/b.md"));
        assert!(!left_out("docs\n", "src/docs"));
        assert!(!left_out("docs\n", "docs.md"));
        assert!(left_out("src/gen\n", "src/gen/x.rs"));
        assert!(!left_out("src/gen\n", "gen/x.rs"));
    }

    #[test]
    fn cleaning_reads_slashes_and_dots_as_docker_does() {
        for pattern in ["/docs", "docs/", "./docs", "docs//", "/./docs/"] {
            assert!(left_out(pattern, "docs/a"), "{pattern}");
        }
        assert!(left_out("a//b\n", "a/b"));
    }

    #[test]
    fn star_and_question_stay_in_one_segment() {
        assert!(left_out("*.md\n", "README.md"));
        assert!(!left_out("*.md\n", "docs/README.md"));
        assert!(left_out("*/*.md\n", "docs/README.md"));
        assert!(left_out("*\n", "anything/at/all"));
        assert!(left_out("file?.txt\n", "file1.txt"));
        assert!(!left_out("file?.txt\n", "file12.txt"));
        assert!(!left_out("file?.txt\n", "file.txt"));
        assert!(!left_out("a?b\n", "a/b"));
    }

    #[test]
    fn double_star_spans_any_number_of_segments() {
        assert!(left_out("**/*.md\n", "README.md"));
        assert!(left_out("**/*.md\n", "a/b/c.md"));
        assert!(left_out("a/**/b\n", "a/b"));
        assert!(left_out("a/**/b\n", "a/x/y/b"));
        assert!(!left_out("a/**/b\n", "x/a/b"));
        assert!(left_out("a/**\n", "a/x"));
        assert!(
            !left_out("a/**\n", "a"),
            "`a/**` doesn't match the file `a`"
        );
        assert!(left_out("**\n", "x"));
    }

    #[test]
    fn comments_and_blank_lines_are_skipped() {
        let ignore = parse("\u{feff}# a comment\n\n   \ntarget\n").unwrap();
        assert!(ignore.excludes("target/x"));
        assert!(!ignore.excludes("# a comment"));
    }

    #[test]
    fn what_cigen_doesnt_read_is_refused_with_its_line() {
        for (text, why) in [
            ("a\n!a/keep\n", "line 2, `!a/keep`: a `!` exception"),
            ("[ab].txt\n", "a character class"),
            ("a\\*\n", "escape"),
            ("a**\n", "inside a path segment"),
            ("**b/c\n", "inside a path segment"),
            ("../a\n", "a `..`"),
            ("/\n", "the context itself"),
            (".\n", "the context itself"),
            ("  #x\n", "a `#` after spaces"),
        ] {
            let error = parse(text).unwrap_err();
            assert!(error.contains(why), "{text:?}: {error}");
        }
    }
}

#[cfg(test)]
mod docker_tests;
