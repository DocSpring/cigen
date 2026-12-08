//! What a pip requirements file lets cigen hash. pip installs whatever a loose requirement
//! (`pytest>=8`) resolves to on the day, so the file's text alone doesn't say what the job ran
//! with: a job whose requirements aren't all pinned runs every time, with the reason.
//!
//! The grammar is small and strict: a requirement is `name[extras]==version` (or `===`), with
//! an optional environment marker and `--hash` options; `-r`/`-c` name another file, which
//! becomes an input and is read the same way; a few options that don't change which versions
//! install are allowed. Anything else (a URL, a path, `-e`, a wildcard, an unknown option) makes
//! the job run every time.
use crate::modules::{in_path, paths};
use regex::Regex;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

static PINNED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^[A-Za-z0-9](?:[A-Za-z0-9._-]*[A-Za-z0-9])?(?:\s*\[[A-Za-z0-9._,\s-]*\])?\s*===?\s*[A-Za-z0-9.+!_-]+\s*(?:;[^\\]*?)?(?:\s+--hash[=\s]\s*[A-Za-z0-9]+:[A-Fa-f0-9]+)*\s*$",
    )
    .expect("a valid pattern")
});

/// Options that don't change which versions install.
const HARMLESS: &[&str] = &[
    "--require-hashes",
    "--prefer-binary",
    "--only-binary",
    "--no-binary",
    "-i",
    "--index-url",
    "--extra-index-url",
];

/// What reading the files found: the files read (inputs) and why the job can't skip, if it
/// can't.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Read {
    pub files: BTreeSet<String>,
    pub problems: Vec<String>,
}

/// Reads `files` (relative to `path`) and every file they include.
pub(super) fn read(root: &Path, path: &str, files: &[String]) -> Read {
    let mut read = Read::default();
    let mut queue: Vec<String> = files.iter().map(|file| in_path(path, file)).collect();
    while let Some(file) = queue.pop() {
        if !read.files.insert(file.clone()) {
            continue;
        }
        let Ok(Some(text)) = crate::tree::read_to_string(root, Path::new(&file)) else {
            read.problems.push(format!("`{file}` can't be read"));
            continue;
        };
        let dir = file.rsplit_once('/').map_or(".", |(dir, _)| dir);
        for (number, line) in logical_lines(&text) {
            let at = format!("`{file}` line {number}");
            match classify(&line) {
                Line::Ignored => {}
                Line::Include(name) => match paths::relative(dir, &name) {
                    Some(included) if !included.contains(['*', '?', '[', '{']) => {
                        queue.push(included);
                    }
                    _ => read
                        .problems
                        .push(format!("{at} includes `{name}`, outside the repository")),
                },
                Line::Loose => read.problems.push(format!(
                    "{at} (`{line}`) isn't pinned with `==`, so pip installs whatever it resolves to on the day"
                )),
            }
        }
    }
    read
}

enum Line {
    Ignored,
    Include(String),
    Loose,
}

fn classify(line: &str) -> Line {
    if line.is_empty() {
        return Line::Ignored;
    }
    for flag in ["-r", "--requirement", "-c", "--constraint"] {
        if let Some(rest) = line.strip_prefix(flag) {
            let rest = rest.strip_prefix('=').unwrap_or(rest);
            if rest.starts_with([' ', '\t']) || line.as_bytes().get(flag.len()) == Some(&b'=') {
                let name = rest.trim();
                if !name.is_empty() && !name.contains([' ', '\t', '$', ':']) {
                    return Line::Include(name.to_string());
                }
            }
        }
    }
    if line.starts_with('-') {
        let flag = line.split([' ', '\t', '=']).next().unwrap_or(line);
        if HARMLESS.contains(&flag) {
            return Line::Ignored;
        }
        return Line::Loose;
    }
    if PINNED.is_match(line) && !line.contains('*') && !line.contains('$') {
        Line::Ignored
    } else {
        Line::Loose
    }
}

/// The file's lines with comments removed and `\` continuations joined, each with its first
/// line's number.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (index, raw) in text.lines().enumerate() {
        // pip strips a comment from a `#` at the start or after whitespace.
        let line = match raw.find(" #").or_else(|| raw.find("\t#")) {
            Some(at) => &raw[..at],
            None if raw.trim_start().starts_with('#') => "",
            None => raw,
        };
        let (line, continued) = match line.trim_end().strip_suffix('\\') {
            Some(line) => (line, true),
            None => (line, false),
        };
        let entry = current.get_or_insert_with(|| (index + 1, String::new()));
        if !entry.1.is_empty() {
            entry.1.push(' ');
        }
        entry.1.push_str(line.trim());
        if !continued {
            lines.extend(current.take());
        }
    }
    lines.extend(current);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loose(line: &str) -> bool {
        matches!(classify(line), Line::Loose)
    }

    #[test]
    fn pinned_requirements_are_hashable() {
        for line in [
            "pytest==8.3.4",
            "requests[socks] == 2.32.3",
            "Django===5.1",
            "pywin32==308; sys_platform == 'win32'",
            "attrs==24.2.0 --hash=sha256:81921eb96de3191c8258c199618104dd27ac608d9366f5e35d011eae1867ede2",
            "--require-hashes",
            "--index-url https://pypi.org/simple",
        ] {
            assert!(!loose(line), "{line}");
        }
    }

    #[test]
    fn anything_else_runs_every_time() {
        for line in [
            "pytest",
            "pytest>=8",
            "pytest~=8.3",
            "pytest==8.*",
            "pytest!=8.0",
            "-e .",
            "./libs/thing",
            "git+https://github.com/example/thing@main",
            "thing @ https://example.com/thing.tar.gz",
            "--pre",
            "--find-links ./wheels",
            "pytest==${VERSION}",
        ] {
            assert!(loose(line), "{line}");
        }
    }

    #[test]
    fn includes_and_continuations() {
        assert!(matches!(classify("-r base.txt"), Line::Include(name) if name == "base.txt"));
        assert!(matches!(classify("--constraint=c.txt"), Line::Include(name) if name == "c.txt"));
        let lines =
            logical_lines("# top\npytest==8.3.4 \\\n  --hash=sha256:ab12\nruff==0.8.0 # lint\n");
        assert_eq!(
            lines,
            vec![
                (1, String::new()),
                (2, "pytest==8.3.4 --hash=sha256:ab12".to_string()),
                (4, "ruff==0.8.0".to_string()),
            ]
        );
    }

    #[test]
    fn included_files_are_read_and_become_inputs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("requirements.txt"),
            "-r base.txt\npytest==8.3.4\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("base.txt"), "requests\n").unwrap();
        let read = read(dir.path(), ".", &["requirements.txt".to_string()]);
        assert_eq!(
            read.files.into_iter().collect::<Vec<_>>(),
            ["base.txt", "requirements.txt"]
        );
        assert_eq!(read.problems.len(), 1);
        assert!(
            read.problems[0].starts_with("`base.txt` line 1"),
            "{:?}",
            read.problems
        );
    }
}
