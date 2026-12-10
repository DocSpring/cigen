//! Documentation a script names (#556 round 12): a `CHANGELOG.md` that `scripts/changelog`
//! reads mentions `$GITHUB_PATH` in prose, which no tool runs. Only its code is searched (a
//! fenced or indented block in Markdown, an indented block in reStructuredText, a listing,
//! literal or indented block in AsciiDoc), since that's all a tool that runs documentation
//! (mask, runme, mdsh, xc) runs. Only when every mention of it is in a place known not to run it
//! (`mentions`): anywhere else, it's read whole.

mod mentions;

/// The documentation formats whose prose is never run.
const DOCS: &[&str] = &[".md", ".markdown", ".mdx", ".rst", ".adoc"];

/// What marks a name as one whose code alone is searched.
pub(super) const CODE_ONLY: &str = "\0code-only";

/// `files`, with each documentation file marked [`CODE_ONLY`] when every mention of it in
/// `text`, which names them, is in a place known not to run it (`mentions`).
pub(super) fn marked(text: &str, files: Vec<String>) -> Vec<String> {
    (files.into_iter())
        .map(|file| {
            if doc(&file) && mentions::code_only(text, &file) {
                format!("{file}{CODE_ONLY}")
            } else {
                file
            }
        })
        .collect()
}

/// A Markdown line without its block quote markers (`>`, each with one space after it).
fn unquoted(line: &str) -> &str {
    let mut rest = line;
    while let Some(inner) = rest.trim_start_matches([' ', '\t']).strip_prefix('>') {
        if rest.len() - rest.trim_start_matches([' ', '\t']).len() > 3 {
            break;
        }
        rest = inner.strip_prefix(' ').unwrap_or(inner);
    }
    rest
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
        // A block quote's markers (`> `), in Markdown: what's inside may be a fence or code.
        let line = if markdown { unquoted(line) } else { line };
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
    use super::code;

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
        // A fence in a block quote is code too.
        let quoted = "> Prose.\n>\n> ```sh\n> echo x >> \"$GITHUB_PATH\"\n> ```\n";
        assert!(code("a.md", quoted).contains("echo x"));
        assert!(!code("a.md", quoted).contains("Prose"));
    }
}
