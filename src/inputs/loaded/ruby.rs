//! What a Ruby file loads. Each `require_relative`, `require`, `load` or `autoload :Name, …` call
//! is found, then its argument read:
//!
//! - a string literal: `require_relative "lib/x"` from the file's directory, `load "tasks/x.rb"`
//!   and `require "./lib/x"` from the working directory;
//! - a path from the file's own place: `File.expand_path("x", __dir__)` (or `__FILE__`, or
//!   `File.dirname(__FILE__)`), `File.join(__dir__, "lib", "x")`, `__dir__ + "/x"` and
//!   `"#{__dir__}/x"`, each with `File.dirname(__FILE__)` in place of `__dir__` too.
//!
//! `require` and `require_relative` add `.rb` to a name without it; `load` never does. A plain
//! `require "x"` goes through the load path (gems, `$LOAD_PATH`), so it isn't read. A
//! `require_relative` cigen can't read (interpolation, a variable) can only name a project file,
//! so it's unresolved: the job's hash is then a value used once.

use super::{Loads, from_working_directory, join};
use once_cell::sync::Lazy;
use regex::Regex;

/// A load call: the method can't follow a `.` or `::` (`YAML.load "x"` is another method) or a
/// word character. `autoload :Name,` reads as a `require`.
static CALL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?:^|[^\w.:@$])(?:(require_relative|require|load)|autoload[ \t]*\(?[ \t]*:\w+[ \t]*,)(?:[ \t]*\(|[ \t]+|\b)[ \t]*",
    )
    .expect("call pattern")
});

/// The file's directory, written one of the ways this module reads.
const DIR: &str = r"(?:__dir__|File\.dirname[ \t]*\(?[ \t]*__FILE__[ \t]*\)?)";
/// A string literal with no interpolation or escape.
const STR: &str = r##"(?:"([^"#\\\n]*)"|'([^'\\\n]*)')"##;

static EXPAND: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"^File\.expand_path[ \t]*\([ \t]*{STR}[ \t]*,[ \t]*({DIR}|__FILE__)[ \t]*\)"
    ))
    .expect("expand pattern")
});
static JOIN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"^File\.join[ \t]*\([ \t]*{DIR}((?:[ \t]*,[ \t]*{STR})+)[ \t]*\)"
    ))
    .expect("join pattern")
});
static PLUS: Lazy<Regex> =
    Lazy::new(|| Regex::new(&format!(r"^{DIR}[ \t]*\+[ \t]*{STR}")).expect("plus pattern"));
static INTERPOLATED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(r##"^"#\{{[ \t]*{DIR}[ \t]*\}}([^"#\\\n]*)""##)).expect("interpolated")
});
static LITERAL: Lazy<Regex> = Lazy::new(|| Regex::new(&format!("^{STR}")).expect("literal"));
static STRINGS: Lazy<Regex> = Lazy::new(|| Regex::new(STR).expect("strings"));

/// A load's argument, read.
enum Argument {
    /// A string literal
    Literal(String),
    /// A path from the file's directory (`from_file` false) or from the file itself
    /// (`File.expand_path("../x", __FILE__)` is the directory's `x`)
    Placed { path: String, from_file: bool },
    /// Anything else
    Other,
}

fn argument(rest: &str) -> Argument {
    let text = |caps: &regex::Captures, at: usize| {
        caps.get(at)
            .or_else(|| caps.get(at + 1))
            .map_or(String::new(), |m| m.as_str().to_string())
    };
    if let Some(caps) = INTERPOLATED.captures(rest) {
        let path = caps[1].trim_start_matches('/').to_string();
        return Argument::Placed {
            path,
            from_file: false,
        };
    }
    if let Some(caps) = LITERAL.captures(rest) {
        return Argument::Literal(text(&caps, 1));
    }
    if let Some(caps) = EXPAND.captures(rest) {
        return Argument::Placed {
            path: text(&caps, 1),
            from_file: &caps[3] == "__FILE__",
        };
    }
    if let Some(caps) = JOIN.captures(rest) {
        let parts: Vec<String> = STRINGS
            .captures_iter(&caps[1])
            .map(|part| text(&part, 1))
            .collect();
        return Argument::Placed {
            path: parts.join("/"),
            from_file: false,
        };
    }
    if let Some(caps) = PLUS.captures(rest) {
        return Argument::Placed {
            path: text(&caps, 1).trim_start_matches('/').to_string(),
            from_file: false,
        };
    }
    Argument::Other
}

/// Whether the text right after a load method's name starts its call (#789): a `(`, a blank, a
/// quote (`'`, `"` or `%`), a heredoc's `<<`, a backslash that ends the line (the call goes on to
/// the next), or the line's end. Anything else, such as a backslash in a regex
/// (`/require_relative\s+/`), isn't one.
fn opens_a_call(after: &str) -> bool {
    match after.chars().next() {
        None | Some('(' | ' ' | '\t' | '\'' | '"' | '%' | '<') => true,
        Some('\\') => matches!(&after[1..], "" | "\r"),
        Some(_) => false,
    }
}

pub(super) fn loads(source: &str, dir: &str, text: &str) -> Loads {
    let code = without_comments(text);
    let mut found = Loads::default();
    for line in code.lines() {
        for caps in CALL.captures_iter(line) {
            if caps
                .get(1)
                .is_some_and(|name| !opens_a_call(&line[name.end()..]))
            {
                continue;
            }
            let method = caps.get(1).map_or("require", |m| m.as_str());
            let rest = &line[caps.get(0).expect("a match").end()..];
            let mut cwd = None;
            let paths: Vec<String> = match (method, argument(rest)) {
                (_, Argument::Placed { path, from_file }) => {
                    join(if from_file { source } else { dir }, &path)
                        .into_iter()
                        .collect()
                }
                ("require_relative", Argument::Literal(path)) => {
                    join(dir, &path).into_iter().collect()
                }
                // `load "x"` looks in the load path and then from the working directory.
                ("load", Argument::Literal(path)) => {
                    let paths = from_working_directory(dir, &path);
                    cwd = Some(path);
                    paths
                }
                // `require` reads a path, not a name, only when it starts `./` or `../`.
                ("require", Argument::Literal(path))
                    if path.starts_with("./") || path.starts_with("../") =>
                {
                    let paths = from_working_directory(dir, &path);
                    cwd = Some(path);
                    paths
                }
                ("require_relative", Argument::Other) => {
                    found.unresolved.push(format!(
                        "`{source}` loads a file with `require_relative {}`, whose path cigen can't work out",
                        rest.trim().trim_end_matches(')').trim()
                    ));
                    continue;
                }
                _ => continue,
            };
            let adds_rb = method != "load";
            if let Some(path) = cwd {
                if adds_rb && !path.ends_with(".rb") {
                    found.cwd.push(format!("{path}.rb"));
                }
                found.cwd.push(path);
            }
            for path in paths {
                if adds_rb && !path.ends_with(".rb") {
                    found.paths.push(format!("{path}.rb"));
                }
                found.paths.push(path);
            }
        }
    }
    found
}

/// `text` with full-line comments and `=begin`/`=end` blocks blanked out. A `#` after code may be
/// inside a string, so it's left alone: reading a load from it only adds an input.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_block = false;
    for line in text.lines() {
        if in_block {
            in_block = !line.starts_with("=end");
        } else if line.starts_with("=begin") {
            in_block = true;
        } else if !line.trim_start().starts_with('#') {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}
