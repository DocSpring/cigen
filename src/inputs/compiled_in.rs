//! The files a Rust source compiles in (#554): `include_str!`, `include_bytes!` and `include!`
//! with a path cigen can read. A crate can compile in a file from outside its own directory
//! (`include_str!("../../docs/schema.md")`), so a job whose inputs are the crate's folder would
//! skip when only that file changed. A static `inputs` list goes stale both ways as code starts
//! and stops including files, so cigen derives them on every hash.
//!
//! Only a macro in code counts, not one in a comment or a string (a test holding source text).
//! Read: a literal path (a plain or raw string), relative to the source file's directory, and
//! `concat!(env!("CARGO_MANIFEST_DIR"), "<literal>")`, relative to the crate's manifest. Any
//! other argument (`concat!(env!("OUT_DIR"), …)`, a macro of the crate's own) isn't read: its
//! file is built output or can't be known here.

mod code;

/// Where one include leads.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Include {
    /// A path relative to the project root, `/`-separated, compiled in as data
    /// (`include_str!`, `include_bytes!`)
    Inside(String),
    /// A path relative to the project root compiled in as Rust (`include!`), whatever its name
    /// (`gen.in`): rustc parses it, so what it includes counts too (#562 review)
    Source(String),
    /// An absolute path, or one whose `..` climbs above the project: cigen can't hash it
    Outside(String),
}

/// What `text`, the source at `source` (relative to the project root, `/`-separated), compiles
/// in. `manifest_dir` is the directory of the nearest `Cargo.toml` above it, when there is one.
pub fn includes(source: &str, text: &str, manifest_dir: Option<&str>) -> Vec<Include> {
    let source_dir = source.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut found = Vec::new();
    for at in code::positions(text, "include") {
        let Some((rust, argument)) = macro_argument(text, at) else {
            continue;
        };
        let (base, path) = match argument {
            Argument::Literal(path) => (source_dir, path),
            // `concat!` joins the text straight onto the directory: `"/../x"` is under it, and
            // text without a leading `/` would name a sibling (`<dir>x`), which isn't read.
            Argument::FromManifest(path) => match (manifest_dir, path.strip_prefix('/')) {
                (Some(dir), Some(rest)) => (dir, rest.to_string()),
                _ => continue,
            },
        };
        found.push(match resolve(base, &path) {
            Include::Inside(path) if rust => Include::Source(path),
            include => include,
        });
    }
    found.sort();
    found.dedup();
    found
}

enum Argument {
    Literal(String),
    FromManifest(String),
}

/// Whether the include macro whose name starts at `at` is `include!` (Rust, not data), and its
/// argument, when it's a form cigen reads.
fn macro_argument(text: &str, at: usize) -> Option<(bool, Argument)> {
    let rest = &text[at..];
    let (name, rest) = ["include_str!", "include_bytes!", "include!"]
        .iter()
        .find_map(|name| Some((*name, rest.strip_prefix(name)?)))?;
    let rust = name == "include!";
    let rest = rest
        .trim_start()
        .strip_prefix(['(', '[', '{'])?
        .trim_start();
    if let Some((path, after)) = string_literal(rest) {
        return closes(after).then_some((rust, Argument::Literal(path)));
    }
    // concat!(env!("CARGO_MANIFEST_DIR"), "/path")
    let rest = rest.strip_prefix("concat!")?.trim_start();
    let rest = rest.strip_prefix(['(', '[', '{'])?.trim_start();
    let rest = rest.strip_prefix("env!")?.trim_start();
    let rest = rest.strip_prefix(['(', '[', '{'])?.trim_start();
    let (variable, rest) = string_literal(rest)?;
    if variable != "CARGO_MANIFEST_DIR" {
        return None;
    }
    let rest = rest
        .trim_start()
        .strip_prefix([')', ']', '}'])?
        .trim_start();
    let rest = rest.strip_prefix(',')?.trim_start();
    let (path, rest) = string_literal(rest)?;
    let rest = rest.trim_start();
    let rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    let rest = rest.strip_prefix([')', ']', '}'])?;
    closes(rest).then_some((rust, Argument::FromManifest(path)))
}

/// Whether the macro's argument list ends here (a trailing comma allowed).
fn closes(after: &str) -> bool {
    let after = after.trim_start();
    let after = after.strip_prefix(',').unwrap_or(after).trim_start();
    after.starts_with([')', ']', '}'])
}

/// A string literal at the start of `text` and what follows it: `"…"` with `\\` and `\"`
/// escapes only, or a raw `r"…"` / `r#"…"#`. Anything else (another escape) isn't read.
fn string_literal(text: &str) -> Option<(String, &str)> {
    if let Some(raw) = text.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let body = raw[hashes..].strip_prefix('"')?;
        let end = format!("\"{}", "#".repeat(hashes));
        let close = body.find(&end)?;
        return Some((body[..close].to_string(), &body[close + end.len()..]));
    }
    let body = text.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, &body[i + 1..])),
            '\\' => match chars.next()? {
                (_, '\\') => out.push('\\'),
                (_, '"') => out.push('"'),
                _ => return None,
            },
            c => out.push(c),
        }
    }
    None
}

/// `path` from the directory `base` (relative to the project root), as a project path.
fn resolve(base: &str, path: &str) -> Include {
    // An absolute path names a place on the build machine, never a project file.
    if path.starts_with('/') || std::path::Path::new(path).is_absolute() {
        return Include::Outside(path.to_string());
    }
    let joined = if base.is_empty() {
        path.to_string()
    } else {
        format!("{base}/{path}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Include::Outside(path.to_string());
                }
            }
            part => parts.push(part),
        }
    }
    Include::Inside(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::{Include, includes};

    fn inside(paths: &[&str]) -> Vec<Include> {
        paths
            .iter()
            .map(|p| Include::Inside(p.to_string()))
            .collect()
    }

    #[test]
    fn a_literal_path_is_relative_to_the_source_file() {
        let text = r#"
            const SCHEMA: &str = include_str!("../../../docs/schema.md");
            static LOGO: &[u8] = include_bytes!( "logo.png" );
            include!("generated/table.rs");
        "#;
        let mut expected = inside(&["docs/schema.md", "server/src/catalog/logo.png"]);
        // `include!` compiles Rust in, whatever its target is named.
        expected.push(Include::Source(
            "server/src/catalog/generated/table.rs".into(),
        ));
        assert_eq!(
            includes("server/src/catalog/fields.rs", text, Some("server")),
            expected
        );
        let text = r#"include!("gen.in"); include!("table"); include_str!("tmpl.rs");"#;
        assert_eq!(
            includes("src/lib.rs", text, None),
            vec![
                Include::Inside("src/tmpl.rs".into()),
                Include::Source("src/gen.in".into()),
                Include::Source("src/table".into()),
            ]
        );
    }

    #[test]
    fn raw_strings_trailing_commas_and_other_brackets_are_read() {
        let text =
            r##"include_str!(r#"a "b".txt"#,); include_bytes![r"c.bin"]; include_str!{"d.md"}"##;
        assert_eq!(
            includes("src/x.rs", text, None),
            inside(&["src/a \"b\".txt", "src/c.bin", "src/d.md"])
        );
    }

    #[test]
    fn a_path_from_the_manifest_dir_is_relative_to_the_crate() {
        let text = r#"let path = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../evals/intent.jsonl"));"#;
        assert_eq!(
            includes("server/core/src/search.rs", text, Some("server/core")),
            inside(&["server/evals/intent.jsonl"])
        );
        // No manifest above it: nothing to resolve from.
        assert_eq!(includes("src/search.rs", text, None), vec![]);
    }

    #[test]
    fn a_path_that_leaves_the_project_is_outside() {
        let text = r#"include_str!("../../../../etc/passwd"); include_bytes!("/usr/share/x");"#;
        assert_eq!(
            includes("a/b/c.rs", text, None),
            vec![
                Include::Outside("../../../../etc/passwd".to_string()),
                Include::Outside("/usr/share/x".to_string()),
            ]
        );
    }

    #[test]
    fn what_cigen_cannot_read_adds_nothing() {
        let text = r#"
            // include_str!("commented.md")
            /* include_str!("block.md") */
            let source = "include_str!(\"quoted.md\")";
            let x = 1; // include_str!("trailing.md")
            my_include_str!("other_macro.md");
            include_str!(concat!(env!("OUT_DIR"), "/built.rs"));
            include_str!(PATH);
            include_str!("escaped\n.md");
            include_dir!("assets");
        "#;
        assert_eq!(includes("src/x.rs", text, Some("")), vec![]);
    }
}
