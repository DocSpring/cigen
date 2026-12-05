//! Here-docs: a body that's data is skipped, and the lines after it read as usual.

use super::{moves, refused};
use crate::inputs::paths::Rules;
use crate::inputs::paths::strict::{Move, strict_moves};

/// Reads `text`, and finds the `cd x` after the here-docs.
fn read_then_cd(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    assert!(
        moves(text).contains(&Move::Cd("x".into())),
        "{text}: {:?}",
        moves(text)
    );
}

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

#[test]
fn a_body_of_data_is_skipped() {
    for text in [
        "cat <<EOF > out\nhello $USER ${HOME}\nEOF\ncd x",
        // Quoted, the body isn't expanded: a template or a substitution is text.
        "cat <<'END'\n${CIGEN_TEMPLATE} $(x) `y`\nEND\ncd x",
        "cat <<\"END\" >> out\na\nEND\ncd x",
        // `<<-` strips leading tabs, from the delimiter's line too.
        "cat <<-EOF\n\thi\n\tEOF\ncd x",
        // A spaced delimiter, with quote removal.
        "cat <<\"true x\"\nhi\ntrue x\ncd x",
        // Two on one line, read in order.
        "cat <<A <<B\na\nA\nb\nB\ncd x",
        "cat <<A; cat <<B\na\nA\nb\nB\ncd x",
    ] {
        read_then_cd(text);
    }
}

#[test]
fn a_body_that_could_run_here_is_refused() {
    for (text, why) in [
        (
            "cat <<EOF\ncd a\nEOF",
            "a here-doc holding a change of directory",
        ),
        (
            "cat <<'EOF'\neval x\nEOF",
            "a here-doc holding a change of directory",
        ),
        (
            "cat <<EOF\n$(pwd)\nEOF",
            "a substitution or assignment in a here-doc",
        ),
        (
            "cat <<EOF\n`pwd`\nEOF",
            "a substitution or assignment in a here-doc",
        ),
        (
            "cat <<EOF\n${CDPATH:=..}\nEOF",
            "a substitution or assignment in a here-doc",
        ),
        (
            "cat <<EOF\n$((x=1))\nEOF",
            "a substitution or assignment in a here-doc",
        ),
        // The second body, read in order, holds the move.
        (
            "cat <<A <<B\na\nA\ncd b\nB",
            "a here-doc holding a change of directory",
        ),
        ("cat <<EOF\nhi", "a here-doc that never ends"),
        ("cat <<EOF", "a here-doc that never ends"),
        // A line with more than the delimiter doesn't end the body.
        ("cat <<EOF\nEOF \nEOFx", "a here-doc that never ends"),
        ("cat <<$X\nx\n$X", "a here-doc delimiter cigen can't read"),
        ("cat <<", "a here-doc with no delimiter"),
    ] {
        refused_because(text, why);
    }
}

#[test]
fn a_here_doc_fed_to_a_shell_is_refused() {
    for text in [
        "sh <<'EOF'\nsh tools/x.sh\nEOF",
        "/bin/bash <<EOF\nmake\nEOF",
        "env FOO=1 zsh <<EOF\nmake\nEOF",
        "python3 - <<'EOF'\nprint(1)\nEOF",
        "ssh host bash -s <<'EOF'\nmake\nEOF",
        // A shell cigen doesn't list, caught by `-s` alone.
        "docker exec -i app ksh93 -s <<'EOF'\nmake\nEOF",
        "source /dev/stdin <<EOF\nmake\nEOF",
    ] {
        refused_because(text, "a here-doc fed to a shell");
    }
    refused_because(
        "while read l; do echo $l; done <<EOF\na\nEOF",
        "a here-doc fed to a compound command",
    );
    let windows = strict_moves("cat <<EOF\nx\nEOF", true, false, &Rules::default());
    assert!(
        matches!(windows.as_slice(), [Move::Unreadable(why)] if why.contains("a here-doc")),
        "{windows:?}"
    );
}
