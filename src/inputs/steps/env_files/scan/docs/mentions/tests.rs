use super::code_only;

/// `scripts/changelog`'s shape: the doc in a variable that reaches only programs that read it,
/// written back from a temporary file the same way.
const CHANGELOG: &str = r###"#!/bin/sh
# Checks CHANGELOG.md. usage: cat notes | sh
CHANGELOG=CHANGELOG.md
if grep -q '^## Unreleased' "$CHANGELOG"; then
  echo "$CHANGELOG has an \"## Unreleased\" section" >&2
  awk '/^## / { inside = ($0 == "## Unreleased"); next } inside && (started || NF) { print }' "$CHANGELOG"
fi
new=$(mktemp)
awk '/^## / { exit } { print }' "$CHANGELOG" > "$new"
{ printf '## %s\n\n' "$version"; section; } >> "$new"
earlier=$(awk 'found || /^## / { found = 1; print }' "$CHANGELOG" | cksum)
after=$(awk -v v="## $version" '$0 == v { seen = 1 }' "$new" | cksum)
if [ "$earlier" != "$after" ]; then
  rm -f "$new"
  exit 1
fi
cat "$new" > "$CHANGELOG"
rm -f "$new"
"###;

#[test]
fn a_doc_only_read_is_code_only() {
    assert!(code_only(CHANGELOG, "CHANGELOG.md"));
    for text in [
        "grep -q x docs/x.md",
        "wc -l < docs/x.md",
        "head -n 3 docs/x.md | tail -n 1",
        "diff docs/x.md docs/y.md > /dev/null",
        "[ -f docs/x.md ] && echo yes",
        "git diff --exit-code docs/x.md",
        "prettier --check docs/x.md",
        "sed -n '1,5p' docs/x.md",
        "# sh docs/x.md runs it",
        "X=docs/x.md\ncat \"$X\"",
        "grep -q x docs/x.md || exit 1",
        "grep x docs/x.md >&2",
    ] {
        assert!(code_only(text, "docs/x.md"), "{text}");
    }
}

/// Every route that runs the doc, or may: the review's rows of #556 rounds 12 and 13.
#[test]
fn any_other_mention_reads_the_doc_whole() {
    for text in [
        // Run by a shell, an interpreter or a runner.
        "sh docs/x.md",
        ". ./docs/x.md",
        "source docs/x.md",
        "bash < docs/x.md",
        "bash -s < docs/x.md  # note",
        "bash -c \"$(cat docs/x.md)\"",
        "eval \"$(cat docs/x.md)\"",
        "cat docs/x.md | sh",
        "sed -n 1p docs/x.md | bash",
        "xargs -a docs/x.md echo",
        "parallel < docs/x.md",
        "while read -r line; do $line; done < docs/x.md",
        "python3 docs/x.md",
        "make -f docs/x.md",
        "bash <(cat docs/x.md)",
        // Copied or linked, then run.
        "cp docs/x.md tools/y.sh && sh tools/y.sh",
        "cat docs/x.md > tools/y.sh; sh tools/y.sh",
        "cat docs/x.md >&tools/y.sh; sh tools/y.sh",
        "ln -sf ../docs/x.md tools/r.sh; sh tools/r.sh",
        // Run as a program.
        "chmod +x docs/x.md && ./docs/x.md",
        "docs/x.md",
        "exec docs/x.md",
        "env docs/x.md",
        // awk or sed given it as their program, or running what they read.
        "awk -f docs/x.md input",
        "awk '{ system($0) }' docs/x.md",
        "awk '{ print | \"sh\" }' docs/x.md",
        "sed -f docs/x.md input",
        "sed 's/^/x/e' docs/x.md",
        // A runner file's include or import, and an environment value.
        "include docs/x.md",
        "-include docs/x.md",
        "MAKEFILES=docs/x.md make s",
        "import 'docs/x.md'",
        "export X=docs/x.md",
        "X=docs/x.md\nexport X\ncat \"$X\"",
        "X=docs/x.md\nsh \"$X\"",
        // A program cigen doesn't know, and no mention at all.
        "tool docs/x.md",
        "sh \"$F\"",
    ] {
        assert!(!code_only(text, "docs/x.md"), "{text}");
    }
    // A copy of the doc in a file the script runs reads it whole; one only read leaves it code-only.
    assert!(!code_only(
        "cat docs/x.md > out.txt\nsh out.txt",
        "docs/x.md"
    ));
    assert!(code_only(
        "cat docs/x.md > out.txt\ngrep x out.txt",
        "docs/x.md"
    ));
}
