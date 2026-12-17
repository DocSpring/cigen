//! Planning reads the project's files through `cigen::tree`, which answers "which file is
//! there" as CI's checkout would: a file git ignores (a local `Cargo.lock`, build output) must
//! never change what a module picks or what a job hashes.
//! A direct filesystem read in `src/inputs` or `src/modules` would answer from the disk, so this
//! fails on one, line by line.
//!
//! A line whose disk read isn't a question about which project files exist (resolving the project
//! root itself, following a tracked link, a temp directory) says why with a `// tree: <why>`
//! comment on the same line or the line above.

#[path = "tree_reads_only/items.rs"]
mod items;
#[path = "tree_reads_only/lexer.rs"]
mod lexer;

use items::{gated_modules, test_lines};
use lexer::{code_only, is_ident, line_comments_kept};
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

/// Whether `code` holds `call`. A call that starts a path (`ignore::`) counts only as a whole
/// segment: `dockerignore::parse` is another module, not the `ignore` crate.
fn names_call(code: &str, call: &str) -> bool {
    if !call.starts_with(is_ident) {
        return code.contains(call);
    }
    code.match_indices(call)
        .any(|(at, _)| !code[..at].ends_with(is_ident))
}

fn names_fs(code: &str) -> bool {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|word| word == "fs")
}

const WAIVER: &str = "// tree: ";

/// The 1-based lines of `text` that read the disk without a waiver, outside the items
/// `#[cfg(test)]` gates.
fn disk_reads(text: &str) -> Vec<usize> {
    // A waiver counts only in a comment: never in a string (`"// tree: x"`).
    let commented = line_comments_kept(text);
    let lines: Vec<&str> = commented.lines().collect();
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
            (DISK.iter().any(|call| names_call(code, call))
                || reads_through_a_type(code)
                || (in_use[index] && names_fs(code)))
                && !line.contains(WAIVER)
                && !(index > 0 && lines[index - 1].contains(WAIVER))
        })
        .map(|index| index + 1)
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
        fn i(p: &Path) -> bool { Path::exists(p) }\n\
        fn j(text: &str) -> bool { dockerignore::parse(text).is_ok() }\n\
        fn k(p: &Path) -> usize { ::ignore::Walk::new(p).count() }\n";
    assert_eq!(disk_reads(text), [1, 2, 3, 4, 5, 8, 12, 14]);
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

/// Round 2 of #466: a waiver counts only in a comment, never inside a string literal.
#[test]
fn a_waiver_inside_a_string_waives_nothing() {
    let text = "fn a(p: &Path) { let _ = \"// tree: x\"; p.exists(); }\n\
        fn b(p: &Path) { p.exists(); } // tree: a temp file\n\
        fn c(p: &Path) {\n    let _ = \"// tree: x\";\n    p.exists();\n}\n";
    assert_eq!(disk_reads(text), [1, 5]);
}
