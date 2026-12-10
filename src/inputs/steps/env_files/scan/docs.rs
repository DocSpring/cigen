//! Documentation a script names (#556 round 12): a `CHANGELOG.md` that `scripts/changelog`
//! reads mentions `$GITHUB_PATH` in prose, which no tool runs. Only its code is searched (a
//! fenced or indented block in Markdown, an indented block in reStructuredText, a listing,
//! literal or indented block in AsciiDoc), since that's all a tool that runs documentation
//! (mask, runme, mdsh, xc) runs. Never when the text naming it may run text itself: a shell or
//! an interpreter, `source` or `.`, `eval`, `xargs`, `parallel`, `while read` or awk's `system`.

use once_cell::sync::Lazy;
use regex::Regex;

/// The documentation formats whose prose is never run.
const DOCS: &[&str] = &[".md", ".markdown", ".mdx", ".rst", ".adoc"];

/// What marks a name as one whose code alone is searched.
pub(super) const CODE_ONLY: &str = "\0code-only";

/// Words that run text: a shell or an interpreter, `source` or `.`, a task runner, and words that
/// always may (`eval`, `xargs`, `parallel`, a `read` loop, awk's `system`).
static RUNNERS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"\b(?:sh|bash|zsh|dash|ksh|mksh|ash|fish|csh|tcsh|pwsh|powershell|source|eval|xargs|parallel|python[0-9.]*|ruby|node|nodejs|deno|bun|perl|php[0-9.]*|lua|tclsh|Rscript|osascript|system|make|gmake|just|task|mask|runme|mdsh|xc|read)\b|(?:^|[\s;&|(`])\.\s",
    )
    .expect("a valid regex")
});

/// Options that make a shell or an interpreter run text it's given rather than a file.
const TEXT_OPTIONS: &[&str] = &[
    "-c",
    "-s",
    "-e",
    "-p",
    "-r",
    "-",
    "--eval",
    "--command",
    "--print",
];

/// Options that give a task runner its file.
const FILE_OPTIONS: &[&str] = &[
    "-f",
    "--file",
    "--makefile",
    "--justfile",
    "--taskfile",
    "--maskfile",
];

/// Whether `code` may run text it doesn't name as a file of its own: each runner word is judged
/// by what follows it on its line. A shell, an interpreter, `source` or `.` given a literal path
/// that isn't documentation runs that file; given nothing (its input), a computed word, a
/// documentation file, a text option, a `<` redirect or a pipe into it, it may run any text. A
/// task runner reads its own file unless given one. `eval`, `xargs`, `parallel`, `read` and
/// `system` always may.
fn runs_text(code: &str) -> bool {
    (RUNNERS.find_iter(code)).any(|found| {
        let word = found.as_str().trim();
        let start = code[..found.start()].rfind('\n').map_or(0, |at| at + 1);
        let end = code[found.end()..]
            .find('\n')
            .map_or(code.len(), |at| found.end() + at);
        let before = &code[start..found.start()];
        let rest = &code[found.end()..end];
        // A word inside a path or a name (`tools/a.sh`, `--shell`) isn't the program.
        let part = before
            .chars()
            .last()
            .is_some_and(|c| !(c.is_whitespace() || ";&|(`\"'{$".contains(c)));
        if part && word != "." {
            return false;
        }
        match word {
            "eval" | "xargs" | "parallel" | "read" | "system" => true,
            "make" | "gmake" | "just" | "task" | "mask" | "runme" | "mdsh" | "xc" => (rest
                .split_whitespace())
            .any(|token| FILE_OPTIONS.iter().any(|option| token.starts_with(option))),
            _ => {
                if before.trim_end().ends_with('|') || rest.contains('<') {
                    return true;
                }
                let mut tokens = rest.split_whitespace();
                loop {
                    match tokens.next() {
                        None => return true,
                        Some(token) if TEXT_OPTIONS.contains(&token) => return true,
                        Some(token) if token.starts_with('-') => {}
                        Some(token) => {
                            return token.contains(['$', '`', '|', ';', '&'])
                                || doc(token.trim_matches(['"', '\'']));
                        }
                    }
                }
            }
        }
    })
}

/// `files`, with each documentation file marked [`CODE_ONLY`] when `text`, which names them,
/// can't run text. Whole-line comments (a shebang among them) don't count.
pub(super) fn marked(text: &str, files: Vec<String>) -> Vec<String> {
    if !files.iter().any(|file| doc(file)) {
        return files;
    }
    let code: String = (text.lines())
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    if runs_text(&code) {
        return files;
    }
    (files.into_iter())
        .map(|file| {
            if doc(&file) {
                format!("{file}{CODE_ONLY}")
            } else {
                file
            }
        })
        .collect()
}

/// Whether `file` is in a documentation format.
fn doc(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    DOCS.iter().any(|ext| lower.ends_with(ext))
}

/// The code in `text`, a documentation file named `file`: every other line blanked, so line
/// structure stays.
pub(super) fn code(file: &str, text: &str) -> String {
    let lower = file.to_ascii_lowercase();
    let markdown = [".md", ".markdown", ".mdx"]
        .iter()
        .any(|ext| lower.ends_with(ext));
    let adoc = lower.ends_with(".adoc");
    let mut fence: Option<(char, usize)> = None;
    let mut out = Vec::new();
    // Whether the line before was prose: an indented line can't start a code block there (a
    // wrapped list item's lines, `  - a\n    b`), in Markdown, reStructuredText or AsciiDoc.
    let mut after_text = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let opener = |c: char| {
            let run = trimmed.chars().take_while(|&x| x == c).count();
            (run >= if adoc { 4 } else { 3 }).then_some(run)
        };
        let fences: &[char] = if markdown {
            &['`', '~']
        } else if adoc {
            &['-', '.']
        } else {
            &[]
        };
        if let Some((c, run)) = fence {
            // A closing fence: the same character, at least as long, nothing after it.
            let closes = opener(c).is_some_and(|own| own >= run)
                && trimmed.trim_start_matches(c).trim().is_empty();
            if closes {
                fence = None;
            } else {
                out.push(line);
            }
            after_text = false;
            continue;
        }
        if indent <= 3
            && let Some((c, run)) = fences.iter().find_map(|&c| opener(c).map(|run| (c, run)))
        {
            fence = Some((c, run));
            after_text = false;
            continue;
        }
        // An indented line after a blank or another code line: a code block, a literal block
        // or a block quote.
        let indented = line.starts_with('\t') || indent >= if markdown { 4 } else { 1 };
        if trimmed.is_empty() {
            after_text = false;
            out.push("");
        } else if indented && !after_text {
            out.push(line);
        } else {
            after_text = true;
            out.push("");
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::{code, marked};

    #[test]
    fn only_code_is_read() {
        let md = "# Changes\n\nA step writing `$GITHUB_PATH` now counts.\n\n```sh\necho x >> \"$GITHUB_PATH\"\n```\n\n    sh tools/a.sh\n";
        let found = code("CHANGELOG.md", md);
        assert!(found.contains("echo x >> \"$GITHUB_PATH\""));
        assert!(found.contains("sh tools/a.sh"));
        assert!(!found.contains("A step writing"));
        // A wrapped list item's lines are prose.
        let list =
            "- `rust` makes the Cargo files\n    inputs: `Cargo.toml` and `.cargo/config.toml`.\n";
        assert!(!code("CHANGELOG.md", list).contains("Cargo.toml"));
        // An unclosed fence runs to the end.
        assert!(code("a.md", "~~~\nb\nc").contains('c'));
        let rst = "Title\n=====\n\nProse `$GITHUB_PATH`.\n\n.. code-block:: sh\n\n   echo x >> \"$GITHUB_PATH\"\n";
        assert!(code("a.rst", rst).contains("echo x"));
        assert!(!code("a.rst", rst).contains("Prose"));
        let adoc = "Prose.\n\n----\necho x >> \"$GITHUB_PATH\"\n----\n\nMore prose.\n";
        assert!(code("a.adoc", adoc).contains("echo x"));
        assert!(!code("a.adoc", adoc).contains("More prose"));
        // Three dashes don't open an AsciiDoc listing block.
        assert!(!code("a.adoc", "Prose.\n\n---\nMore prose.\n").contains("More prose"));
    }

    #[test]
    fn a_text_that_may_run_text_leaves_documentation_whole() {
        // A shell given a script of its own runs that file, and a task runner its own file.
        let readme = "Check it:\n\n    sh scripts/changelog check\n    make test\n    tools/a.sh\n";
        assert_eq!(
            marked(readme, vec!["CHANGELOG.md".into()])[0],
            "CHANGELOG.md\0code-only"
        );
        let files = || vec!["CHANGELOG.md".to_string(), "a.sh".to_string()];
        let changelog = "#!/bin/sh\n# usage: cat notes | sh\nCHANGELOG=CHANGELOG.md\ngrep -q x \"$CHANGELOG\"\n";
        assert_eq!(marked(changelog, files())[0], "CHANGELOG.md\0code-only");
        assert_eq!(marked(changelog, files())[1], "a.sh");
        for text in [
            "sh README.md",
            ". ./notes.md",
            "source notes.md",
            "bash < notes.md",
            "eval \"$(cat notes.md)\"",
            "xargs -a notes.md echo",
            "parallel < notes.md",
            "while read -r line; do $line; done < notes.md",
            "awk '{ system($0) }' notes.md",
            "python3 notes.md",
            "cat notes.md | sh",
            "sh -c \"$(cat notes.md)\"",
            "sh \"$F\"",
            "make -f notes.md",
            "sh",
        ] {
            assert_eq!(marked(text, files())[0], "CHANGELOG.md", "{text}");
        }
    }
}
