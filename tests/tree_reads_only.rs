//! Planning reads the project's files through `cigen::tree`, which answers "which file is
//! there" as CI's checkout would: a file git ignores (a local `Cargo.lock`, build output) must
//! never change what a module picks or what a job hashes.
//! A direct filesystem read in `src/inputs` or `src/modules` would answer from the disk, so this
//! fails on one, line by line.
//!
//! A line whose disk read isn't a question about which project files exist (resolving the project
//! root itself, following a tracked link, a temp directory) says why with a `// tree: <why>`
//! comment on the same line or the line above.

use std::path::{Path, PathBuf};

/// Calls that answer from the disk.
const DISK: &[&str] = &[
    "std::fs::",
    "fs::read",
    "fs::metadata",
    "fs::symlink_metadata",
    "fs::read_link",
    "fs::read_dir",
    "File::open",
    ".is_file()",
    ".is_dir()",
    ".exists()",
    ".try_exists()",
    "WalkDir",
    ".metadata()",
    ".read_link()",
    ".read_dir()",
    ".canonicalize()",
    ".is_symlink()",
    ".symlink_metadata()",
    "OpenOptions",
    "std::fs as",
    "use std::fs::{",
    "fs::canonicalize",
    "fs::exists",
    // The `ignore` crate's walker reads the disk and its own ignore rules.
    "ignore::",
];

/// Disk reads written through a type (`Path::is_file(p)`, `P2::exists(p)` with any alias), or
/// passed as a function (`.filter(Path::is_file)`): the name before them isn't `tree`.
const THROUGH_A_TYPE: &[&str] = &[
    "::is_file",
    "::is_dir",
    "::exists",
    "::try_exists",
    "::is_symlink",
    "::metadata",
    "::symlink_metadata",
    "::canonicalize",
    "::read_link",
    "::read_dir",
];

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn reads_through_a_type(code: &str) -> bool {
    THROUGH_A_TYPE.iter().any(|call| {
        code.match_indices(call).any(|(at, _)| {
            let after = code[at + call.len()..].chars().next();
            let name = code[..at]
                .rsplit(|c: char| !is_ident(c))
                .next()
                .unwrap_or_default();
            !after.is_some_and(is_ident) && name != "tree"
        })
    })
}

/// `text` with every comment and the inside of every string and char literal blanked out
/// (newlines kept), so a brace or a `//` in a literal (`'{'`, `"https://…"`) counts for nothing.
fn code_only(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        if c == '/' && next == Some('/') {
            while at < chars.len() && chars[at] != '\n' {
                out.push(' ');
                at += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while at < chars.len() {
                if chars[at] == '/' && chars.get(at + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    at += 2;
                } else if chars[at] == '*' && chars.get(at + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    at += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[at]));
                    at += 1;
                }
            }
        } else if c == 'r'
            && (next == Some('"') || next == Some('#'))
            && !chars[..at].last().is_some_and(|&p| is_ident(p))
        {
            // A raw string: `r"…"`, `r#"…"#`.
            let mut hashes = 0;
            let mut look = at + 1;
            while chars.get(look) == Some(&'#') {
                hashes += 1;
                look += 1;
            }
            if chars.get(look) != Some(&'"') {
                out.push(c);
                at += 1;
                continue;
            }
            out.push(c);
            out.extend(std::iter::repeat_n(' ', look - at));
            at = look + 1;
            while at < chars.len() {
                if chars[at] == '"' && (1..=hashes).all(|n| chars.get(at + n) == Some(&'#')) {
                    out.push('"');
                    out.extend(std::iter::repeat_n(' ', hashes));
                    at += 1 + hashes;
                    break;
                }
                out.push(blank(chars[at]));
                at += 1;
            }
        } else if c == '"' {
            out.push('"');
            at += 1;
            while at < chars.len() && chars[at] != '"' {
                if chars[at] == '\\' {
                    out.push(' ');
                    at += 1;
                }
                if at < chars.len() {
                    out.push(blank(chars[at]));
                    at += 1;
                }
            }
            if at < chars.len() {
                out.push('"');
                at += 1;
            }
        } else if c == '\'' {
            // A char literal (`'{'`, `'\\''`), never a lifetime (`'a`), which has no closing quote.
            let end = if next == Some('\\') {
                (at + 3..chars.len().min(at + 12)).find(|&n| chars[n] == '\'')
            } else {
                (chars.get(at + 2) == Some(&'\'')).then_some(at + 2)
            };
            match end {
                Some(end) => {
                    out.push('\'');
                    out.extend(std::iter::repeat_n(' ', end - at - 1));
                    out.push('\'');
                    at = end + 1;
                }
                None => {
                    out.push(c);
                    at += 1;
                }
            }
        } else {
            out.push(c);
            at += 1;
        }
    }
    out
}

fn names_fs(code: &str) -> bool {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word == "fs")
}

const WAIVER: &str = "// tree: ";

/// The items `#[cfg(test)]` gates in `code` (from [`code_only`]), as 0-based line ranges: from
/// the attribute through a `mod x;` line, or through the line that closes the item's braces.
/// Each comes with the line the item itself starts on, after any other attributes.
fn test_items(code: &[&str]) -> Vec<(usize, usize, usize)> {
    let mut items = Vec::new();
    let mut index = 0;
    while index < code.len() {
        if code[index].trim() != "#[cfg(test)]" {
            index += 1;
            continue;
        }
        let first = index;
        index += 1;
        let mut start = None;
        let mut depth = 0i32;
        let mut opened = false;
        while index < code.len() {
            let line = code[index];
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
            opened |= line.contains('{');
            let attribute = line.trim_start().starts_with("#[");
            if !attribute && start.is_none() && !line.trim().is_empty() {
                start = Some(index);
            }
            index += 1;
            if !attribute && ((opened && depth <= 0) || (!opened && line.trim_end().ends_with(';')))
            {
                break;
            }
        }
        items.push((first, start.unwrap_or(index - 1), index - 1));
    }
    items
}

/// The 0-based lines of the items `#[cfg(test)]` gates.
fn test_lines(code: &[&str]) -> std::collections::BTreeSet<usize> {
    test_items(code)
        .into_iter()
        .flat_map(|(first, _, last)| first..=last)
        .collect()
}

/// The 1-based lines of `text` that read the disk without a waiver, outside the items
/// `#[cfg(test)]` gates.
fn disk_reads(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let stripped = code_only(text);
    let code_lines: Vec<&str> = stripped.lines().collect();
    let gated = test_lines(&code_lines);
    // The lines of each `use std::…;` statement: one naming `fs` brings in its reads unqualified.
    let mut in_use = vec![false; lines.len()];
    let mut open = false;
    for (index, line) in code_lines.iter().enumerate() {
        let code = line.trim_start();
        let code = code.strip_prefix("pub ").unwrap_or(code);
        open = open || code.starts_with("use std::");
        in_use[index] = open;
        if code.contains(';') {
            open = false;
        }
    }
    (0..lines.len())
        .filter(|index| !gated.contains(index))
        .filter(|&index| {
            let line = lines[index];
            let code = code_lines.get(index).copied().unwrap_or_default();
            (DISK.iter().any(|call| code.contains(call))
                || reads_through_a_type(code)
                || (in_use[index] && names_fs(code)))
                && !line.contains(WAIVER)
                && !(index > 0 && lines[index - 1].contains(WAIVER))
        })
        .map(|index| index + 1)
        .collect()
}

/// The files and directories of the modules `path` declares under `#[cfg(test)]` (a
/// `#[cfg(test)] mod name;` line): `name.rs` and `name/` beside a `mod.rs`, under `path`'s stem
/// for any other file.
fn gated_modules(path: &Path, text: &str) -> Vec<PathBuf> {
    let stripped = code_only(text);
    let lines: Vec<&str> = stripped.lines().collect();
    let parent = path.parent().unwrap();
    let dir = match path.file_stem().and_then(|stem| stem.to_str()) {
        Some("mod" | "lib" | "main") => parent.to_path_buf(),
        Some(stem) => parent.join(stem),
        None => return Vec::new(),
    };
    // Only an item that is itself `mod x;`: a `mod` line inside a gated item's braces (or after
    // one the braces never closed) is never taken for it.
    test_items(&lines)
        .into_iter()
        .filter(|&(_, start, last)| start == last)
        .filter_map(|(_, start, _)| {
            let code = lines[start].trim();
            let code = code.strip_prefix("pub ").unwrap_or(code);
            code.strip_prefix("mod ")?.strip_suffix(';').map(str::trim)
        })
        .flat_map(|name| [dir.join(format!("{name}.rs")), dir.join(name)])
        .collect()
}

fn is_test_file(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == "tests")
        || path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == "tests.rs" || name.ends_with("_tests.rs"))
}

#[test]
fn planning_reads_project_files_only_through_the_tree() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in [
        "src/inputs",
        "src/inputs.rs",
        "src/modules",
        "src/modules.rs",
    ] {
        if !root.join(dir).exists() {
            continue;
        }
        for entry in walkdir::WalkDir::new(root.join(dir)) {
            let path = entry.unwrap().path().to_path_buf();
            if path.extension().is_some_and(|extension| extension == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                files.push((path, text));
            }
        }
    }
    let gated: Vec<PathBuf> = files
        .iter()
        .flat_map(|(path, text)| gated_modules(path, text))
        .collect();
    let mut reads = Vec::new();
    for (path, text) in &files {
        let relative = path.strip_prefix(root).unwrap();
        if is_test_file(relative) || gated.iter().any(|module| path.starts_with(module)) {
            continue;
        }
        for line in disk_reads(text) {
            reads.push(format!("{}:{line}", relative.display()));
        }
    }
    assert!(
        reads.is_empty(),
        "these read the disk, not cigen::tree (so an ignored file would count): {reads:#?}"
    );
}

#[test]
fn a_read_is_caught_and_a_waiver_or_a_test_module_passes() {
    let text = "fn a(p: &Path) -> bool {\n    p.is_file()\n}\n\
        fn b() {\n    // tree: a temp file\n    std::fs::read(\"/tmp/x\");\n}\n\
        fn c() { std::fs::read(\"/tmp/y\"); } // tree: a temp file\n\
        // p.exists() in a comment\n\
        #[cfg(test)]\nmod tests { fn t(p: &Path) { p.exists(); } }\n\
        #[cfg(test)]\nmod other_tests;\n\
        fn d(p: &Path) -> bool { p.is_symlink() }\n\
        use std::fs as disk;\n\
        fn e(p: &Path) -> bool { p.symlink_metadata().is_ok() }\n\
        #[cfg(test)]\nmod more {\n    fn t(p: &Path) { p.exists(); }\n}\n\
        fn f(p: &Path) -> bool { p.exists() }\n";
    assert_eq!(disk_reads(text), [2, 14, 15, 16, 21]);
}

/// Review of #443, probe 07b: `fs` brought in by a `use std::{…}` list (on one line or several),
/// a read written through a type or an alias of one, and the `ignore` crate's walker.
#[test]
fn reads_through_a_use_list_a_type_or_the_ignore_crate_are_caught() {
    let text = "use std::{fs, path::Path as P2};\n\
        fn d(p: &Path) -> bool { fs::canonicalize(p).is_ok() }\n\
        fn e(p: &Path) -> bool { fs::exists(p).unwrap_or(false) }\n\
        fn f(p: &Path) -> bool { P2::is_file(p) }\n\
        fn g(p: &Path) -> usize { ignore::Walk::new(p).count() }\n\
        use std::{\n    collections::BTreeMap,\n    fs,\n};\n\
        use std::{collections::BTreeSet, path::PathBuf};\n\
        fn h(root: &Path, p: &Path) -> bool { crate::tree::is_file(root, p).unwrap_or(false) }\n\
        fn i(p: &Path) -> bool { Path::exists(p) }\n";
    assert_eq!(disk_reads(text), [1, 2, 3, 4, 5, 8, 12]);
}

/// A file whose `mod` line a `#[cfg(test)]` gates is test code, as an inline test module is.
#[test]
fn a_module_file_gated_by_cfg_test_is_skipped() {
    let text = "mod real;\n#[cfg(test)]\nmod plain_parameters;\n#[cfg(test)]\npub mod probes;\n";
    let base = Path::new("src/modules");
    assert_eq!(
        gated_modules(&base.join("mod.rs"), text),
        [
            base.join("plain_parameters.rs"),
            base.join("plain_parameters"),
            base.join("probes.rs"),
            base.join("probes"),
        ]
    );
    assert_eq!(
        gated_modules(&base.join("rust.rs"), "#[cfg(test)]\nmod tests;\n"),
        [base.join("rust/tests.rs"), base.join("rust/tests")]
    );
}

/// Review of #466, probe p11: a brace or a `//` inside a literal never stretches a gated item,
/// so it can't hide the next real item's reads or take a real `mod` line for a gated one; a
/// method passed by path is a read; a lifetime isn't a char literal.
#[test]
fn literals_never_stretch_a_gate_and_a_method_passed_by_path_is_a_read() {
    let base = Path::new("src/modules");
    for text in [
        "#[cfg(test)]\nfn helper() -> char { '{' }\nmod real;\n",
        "#[cfg(test)]\nmod tests {\n    const X: char = '{';\n}\nmod real;\n",
        "#[cfg(test)]\nmod tests { const S: &str = \"{ // }\"; }\nmod real;\n",
        "#[cfg(test)]\nfn raw() -> &'static str { r#\"{\"# }\nmod real;\n",
    ] {
        assert!(
            gated_modules(&base.join("mod.rs"), text).is_empty(),
            "{text}"
        );
    }
    let text = "#[cfg(test)]\nmod tests { const U: &str = \"https://x\"; }\n\
        fn f(p: &Path) -> bool { p.exists() }\n\
        fn g(paths: &[PathBuf]) -> usize { paths.iter().filter(|p| Path::is_file(p)).count() }\n\
        fn h(paths: Vec<PathBuf>) -> usize { paths.into_iter().filter(Path::is_file).count() }\n\
        fn i<'a>(p: &'a Path) -> bool { p.is_dir() }\n\
        fn j(root: &Path, p: &Path) -> bool { tree::is_file(root, p).unwrap_or(false) }\n\
        fn k(p: &Path) -> &str { \"p.exists() in a string\" }\n";
    assert_eq!(disk_reads(text), [3, 4, 5, 6]);
}
