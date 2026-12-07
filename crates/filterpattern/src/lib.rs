//! GitHub Actions' filter patterns (`branches`, `tags`, `paths`), as GitHub's "Filter pattern
//! cheat sheet" documents them, compiled to anchored regular expressions:
//!
//! - `*` matches zero or more characters but not `/`; `**` matches any characters, `/` and line
//!   breaks too, and `**/` where a path part starts may match nothing (`**/README.md` matches
//!   `README.md`, `a/**/b` matches `a/b`; `a**/b` keeps its `/`).
//! - `?` and `+` make the character or `[...]` before them optional or repeated.
//! - `[...]` matches one letter or digit it lists, or one in a range of `a-z`, `A-Z` or `0-9`.
//! - `!` at the start makes a pattern negative; anywhere else it's a plain character.
//! - `\` makes the next character literal.
//!
//! A list of patterns is read in order, and the last one that matches decides: a negative one
//! excludes what an earlier positive one matched, and a later positive one includes it again.
//!
//! What the cheat sheet leaves undefined (a `?` after `*`, `***`, `!!`, `[^a]`, a range such as
//! `a-Z`) is an error, never a guess. An empty list matches nothing; `triggers:` refuses one. The regex uses only syntax Rust's `regex` and Java's share, so
//! CircleCI's `matches` condition can take it too.

use regex::Regex;
use std::fmt;

/// A pattern that isn't one, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError {
    pub pattern: String,
    pub reason: String,
}

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the filter pattern `{}` {}", self.pattern, self.reason)
    }
}

impl std::error::Error for PatternError {}

/// One filter pattern.
#[derive(Debug, Clone)]
pub struct Pattern {
    source: String,
    negated: bool,
    regex: Regex,
}

/// What the last piece of the regex was, to know what `?` and `+` may follow.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    Nothing,
    /// A character or a `[...]`: `?` and `+` may follow it.
    Atom,
    /// `*`, `**` or a `?` or `+`: nothing may repeat it.
    Repeat,
}

impl Pattern {
    pub fn parse(pattern: &str) -> Result<Pattern, PatternError> {
        let error = |reason: &str| PatternError {
            pattern: pattern.to_string(),
            reason: reason.to_string(),
        };
        let (negated, body) = match pattern.strip_prefix('!') {
            Some(body) => (true, body),
            None => (false, pattern),
        };
        if body.is_empty() {
            return Err(error("is empty"));
        }
        if body.starts_with('!') {
            return Err(error(
                "starts with `!!`, which GitHub's rules don't define: write `\\!` for a literal `!`",
            ));
        }
        let chars: Vec<char> = body.chars().collect();
        let mut regex = String::from("^");
        let mut last = Last::Nothing;
        let mut index = 0;
        while index < chars.len() {
            let char = chars[index];
            index += 1;
            match char {
                '\\' => {
                    let Some(&next) = chars.get(index) else {
                        return Err(error("ends with `\\`, which must come before a character"));
                    };
                    index += 1;
                    push_literal(&mut regex, next);
                    last = Last::Atom;
                }
                '*' => {
                    // `**/` may match nothing only where a path part starts: `a/**/b` matches
                    // `a/b`, but `a**/b` must keep its `/`.
                    let part_start = index == 1 || chars[index - 2] == '/';
                    let mut stars = 1;
                    while chars.get(index) == Some(&'*') {
                        stars += 1;
                        index += 1;
                    }
                    match stars {
                        1 => regex.push_str("[^/]*"),
                        // `(?s:…)`: `**` crosses every character, line breaks included, in
                        // Rust and in Java alike.
                        2 if part_start && chars.get(index) == Some(&'/') => {
                            index += 1;
                            regex.push_str("(?s:.*/)?");
                        }
                        2 => regex.push_str("(?s:.*)"),
                        _ => {
                            return Err(error("has three or more `*` in a row: write `*` or `**`"));
                        }
                    }
                    last = Last::Repeat;
                }
                '?' | '+' => {
                    if last != Last::Atom {
                        return Err(error(&format!(
                            "has a `{char}` that must follow a character or a `[...]`, which it repeats: write `\\{char}` for a literal `{char}`"
                        )));
                    }
                    regex.push(char);
                    last = Last::Repeat;
                }
                '[' => {
                    let Some(length) = chars[index..].iter().position(|&c| c == ']') else {
                        return Err(error("has a `[` that isn't closed with `]`"));
                    };
                    let set = &chars[index..index + length];
                    index += length + 1;
                    regex.push_str(&bracket(set).map_err(|reason| error(&reason))?);
                    last = Last::Atom;
                }
                _ => {
                    push_literal(&mut regex, char);
                    last = Last::Atom;
                }
            }
        }
        regex.push('$');
        let compiled = Regex::new(&regex).map_err(|e| error(&format!("didn't compile: {e}")))?;
        Ok(Pattern {
            source: pattern.to_string(),
            negated,
            regex: compiled,
        })
    }

    /// Whether the pattern matches `name`, ignoring a leading `!`.
    pub fn is_match(&self, name: &str) -> bool {
        self.regex.is_match(name)
    }

    pub fn is_negated(&self) -> bool {
        self.negated
    }

    /// The pattern as written.
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// The anchored regex, without the `!`.
    pub fn regex(&self) -> &str {
        self.regex.as_str()
    }
}

/// A `[...]`'s contents as a regex class.
fn bracket(set: &[char]) -> Result<String, String> {
    if set.is_empty() {
        return Err("has an empty `[]`".into());
    }
    let mut class = String::from("[");
    let mut index = 0;
    while index < set.len() {
        let first = set[index];
        if !first.is_ascii_alphanumeric() {
            return Err(format!(
                "has `{first}` in a `[...]`, which takes only letters and digits, and ranges of them"
            ));
        }
        if set.get(index + 1) == Some(&'-') && index + 2 < set.len() {
            let end = set[index + 2];
            let same_kind = (first.is_ascii_lowercase() && end.is_ascii_lowercase())
                || (first.is_ascii_uppercase() && end.is_ascii_uppercase())
                || (first.is_ascii_digit() && end.is_ascii_digit());
            if !same_kind || first > end {
                return Err(format!(
                    "has the range `{first}-{end}` in a `[...]`: a range must run upwards within a-z, A-Z or 0-9"
                ));
            }
            class.push(first);
            class.push('-');
            class.push(end);
            index += 3;
        } else {
            class.push(first);
            index += 1;
        }
    }
    class.push(']');
    Ok(class)
}

fn push_literal(regex: &mut String, char: char) {
    regex.push_str(&regex::escape(char.encode_utf8(&mut [0; 4])));
}

/// An ordered list of patterns, as `branches:` or `tags:` takes it.
#[derive(Debug, Clone)]
pub struct Patterns(Vec<Pattern>);

impl Patterns {
    /// Parses every pattern. A list of only negative patterns is an error, as it is on GitHub.
    pub fn parse<'a>(
        patterns: impl IntoIterator<Item = &'a str>,
    ) -> Result<Patterns, PatternError> {
        let patterns = patterns
            .into_iter()
            .map(Pattern::parse)
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(first) = patterns.first()
            && patterns.iter().all(Pattern::is_negated)
        {
            return Err(PatternError {
                pattern: first.source.clone(),
                reason: "is negative, and a list of patterns needs at least one pattern without `!` for it to exclude from".into(),
            });
        }
        Ok(Patterns(patterns))
    }

    /// Whether the list selects `name`: the last pattern that matches decides, and none means no.
    pub fn is_match(&self, name: &str) -> bool {
        self.0
            .iter()
            .rev()
            .find(|pattern| pattern.is_match(name))
            .is_some_and(|pattern| !pattern.is_negated())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Pattern> {
        self.0.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
