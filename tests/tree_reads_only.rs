//! Planning reads the project's files through `cigen::tree`, which answers "which file is
//! there" as CI's checkout would: a file git ignores (a local `Cargo.lock`, build output) must
//! never change what a module picks or what a job hashes.
//! A direct filesystem read in `src/inputs` or `src/modules` would answer from the disk, so this
//! fails on one, line by line.
//!
//! A line whose disk read isn't a question about which project files exist (resolving the project
//! root itself, following a tracked link, a temp directory) says why with a `// tree: <why>`
//! comment on the same line or the line above.

use std::path::Path;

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
];

const WAIVER: &str = "// tree: ";

/// The 1-based lines of `text` that read the disk without a waiver, before any test module.
fn disk_reads(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let end = lines
        .iter()
        .position(|line| line.trim() == "#[cfg(test)]")
        .unwrap_or(lines.len());
    (0..end)
        .filter(|&index| {
            let line = lines[index];
            let code = line.split("//").next().unwrap_or_default();
            DISK.iter().any(|call| code.contains(call))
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
    let mut reads = Vec::new();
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
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap();
            if path.extension().is_none_or(|extension| extension != "rs") || is_test_file(relative)
            {
                continue;
            }
            let text = std::fs::read_to_string(path).unwrap();
            for line in disk_reads(&text) {
                reads.push(format!("{}:{line}", relative.display()));
            }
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
        #[cfg(test)]\nmod tests { fn t(p: &Path) { p.exists(); } }\n";
    assert_eq!(disk_reads(text), [2]);
}
