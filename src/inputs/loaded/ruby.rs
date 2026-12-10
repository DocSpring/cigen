//! What a Ruby file loads: `require_relative "x"`, `load "x"`, and `require`, `require_relative`
//! or `load` of `File.expand_path("x", __dir__)` (or `__FILE__`, `File.dirname(__FILE__)`).
//! A plain `require "x"` goes through the load path (gems, `$LOAD_PATH`), so it isn't read.

use super::join;
use once_cell::sync::Lazy;
use regex::Regex;

/// A load with a literal argument. The method can't follow a `.` or `::` (`YAML.load "x"` is
/// another method) or a word character (`autoload`). The literal holds no `#` (interpolation)
/// and no escape.
static LOAD: Lazy<Regex> = Lazy::new(|| {
    Regex::new(concat!(
        r#"(?:^|[^\w.:])(require_relative|require|load)\b[ \t]*\(?[ \t]*"#,
        r##"(?:"(?P<dq>[^"#\\\n]*)"|'(?P<sq>[^'\\\n]*)'"##,
        r##"|File\.expand_path[ \t]*\([ \t]*(?:"(?P<edq>[^"#\\\n]*)"|'(?P<esq>[^'\\\n]*)')[ \t]*,[ \t]*"##,
        r#"(?P<base>__dir__|__FILE__|File\.dirname[ \t]*\(?[ \t]*__FILE__[ \t]*\)?)[ \t]*\))"#,
    ))
    .expect("load pattern")
});

pub(super) fn loads(source: &str, dir: &str, text: &str) -> Vec<String> {
    let code = without_comments(text);
    let mut found = Vec::new();
    for caps in LOAD.captures_iter(&code) {
        let method = &caps[1];
        let literal = caps.name("dq").or_else(|| caps.name("sq"));
        let expanded = caps.name("edq").or_else(|| caps.name("esq"));
        let paths: Vec<String> = match (literal, expanded) {
            // File.expand_path("x", __dir__) is `dir/x`; with __FILE__ it's `source/x`, so
            // "../x" names `dir/x`.
            (None, Some(path)) => {
                let base = if &caps["base"] == "__FILE__" {
                    source
                } else {
                    dir
                };
                join(base, path.as_str()).into_iter().collect()
            }
            (Some(path), None) => match method {
                "require_relative" => join(dir, path.as_str()).into_iter().collect(),
                // `load "x"` looks in the load path and then from the working directory: the
                // project root, where CI runs, and the file's own directory both count.
                "load" => [join("", path.as_str()), join(dir, path.as_str())]
                    .into_iter()
                    .flatten()
                    .collect(),
                _ => continue,
            },
            _ => continue,
        };
        // `require` and `require_relative` add `.rb` to a name without it; `load` never does.
        let adds_rb = method != "load";
        for path in paths {
            if adds_rb && !path.ends_with(".rb") {
                found.push(format!("{path}.rb"));
            }
            found.push(path);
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
