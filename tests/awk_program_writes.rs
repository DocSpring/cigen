//! #610: an `awk` program that writes a file from inside its text (`print > "f"`, `>>`) writes
//! where cigen doesn't read: the job always runs, as for a shell redirection outside the project.
//! A `>` that compares (in a pattern, or in parentheses) or sits in a string is read as before
//! (one with a `$` field beside it is refused already, since only a proven filter holds its own
//! `$`).
//! A write whose path a variable holds is placed like the literal path it holds.

mod support;

use support::working_directory::{always_runs_warning, block_step, fixture_in};

const AWK_WRITE: &str = "an `awk` program that writes a file";

fn warning(step: &str) -> Option<String> {
    let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
    always_runs_warning(&repo)
}

#[test]
fn an_awk_program_that_writes_a_file_always_runs() {
    for step in [
        "awk 'BEGIN { print \"x\" > \"/usr/local/bin/x\" }'",
        "awk 'BEGIN{print \"x\">\"/usr/local/bin/x\"}'",
        "awk '{ print >> \"/etc/apt/sources.list.d/x.list\" }' tools/check.sh",
        "awk '{ printf \"%s\\n\", NR > \"out.txt\" }' tools/check.sh",
        "awk '{ print (\"a\") > FILENAME \".bak\" }' tools/check.sh",
        "awk -F, '/x/ { print > \"/usr/local/bin/x\" }' tools/check.sh",
        // A `/` cigen can't tell from division doesn't hide the redirection after it.
        "awk '{ print NR++ / 2 > \"/usr/local/bin/x\"; y = 1/3 }' tools/check.sh",
        // Two steps: the program a later one runs.
        "awk 'BEGIN { print \"#!/bin/sh\" > \"/usr/local/bin/x\" }'\nx",
    ] {
        let warning = warning(step).unwrap_or_else(|| panic!("{step} was read"));
        assert!(warning.contains(AWK_WRITE), "{step}\n{warning}");
    }
}

#[test]
fn an_awk_program_that_compares_or_prints_a_sign_is_read() {
    for step in [
        "awk 'NR > 1 { print }' tools/check.sh",
        "awk 'NR>1' tools/check.sh",
        "awk '{ if (NR > 2) print }' tools/check.sh",
        "awk '{ print (NR > 2) }' tools/check.sh",
        "awk '{ print \"a > b\" }' tools/check.sh",
    ] {
        assert_eq!(warning(step), None, "{step}");
    }
}

/// A path a variable of the step holds is placed like the literal path (#610's first part,
/// which main already reads so).
#[test]
fn a_write_to_a_path_a_variable_holds_is_placed_like_the_path() {
    for (step, reason) in [
        (
            "X=/usr/local/bin/x; echo hi > \"$X\"",
            "a write outside the project",
        ),
        (
            "for f in /usr/local/bin/x; do echo hi > \"$f\"; done",
            "a write outside the project",
        ),
        (
            "X=/etc/x; sed -i s/a/b/ \"$X\"",
            "an in-place edit of a file outside the project",
        ),
        (
            "X=/usr/local/bin/x; curl -o \"$X\" https://example.com/x",
            "a download to a file outside",
        ),
        (
            "X=/usr/local/bin/x; cat tools/check.sh | tee \"$X\"",
            "a write outside the project",
        ),
    ] {
        let warning = warning(step).unwrap_or_else(|| panic!("{step} was read"));
        assert!(warning.contains(reason), "{step}\n{warning}");
    }
}
