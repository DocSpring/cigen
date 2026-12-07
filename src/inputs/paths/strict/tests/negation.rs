//! `!` negates a pipeline only where a command starts: elsewhere it's an argument (`test ! -f x`,
//! `[ ! -d x ]`, `find . ! -name x`), which the grammar reads like any other word.

use super::*;

#[test]
fn a_bang_argument_is_a_word() {
    for text in [
        "test ! -f x",
        "[ ! -d x ]",
        "find . ! -name x",
        "test ! -f x && cd a",
        "if [ ! -d a ]; then cd a; fi",
    ] {
        assert_eq!(refused(text), None, "{text}");
    }
    assert_eq!(
        moves("test ! -f x && cd a"),
        [Command, And, Cd("a".into()), End]
    );
}

#[test]
fn a_bang_where_a_command_starts_still_negates() {
    for text in [
        "! cd a",
        "true && ! cd a",
        "if ! cd a; then :; fi",
        "if true; then ! cd a; fi",
        "while ! cd a; do :; done",
    ] {
        let why = refused(text).unwrap_or_else(|| panic!("{text} was read"));
        assert!(why.contains("after `!`"), "{text}: {why}");
    }
    // A negated command that doesn't move is read, as before.
    assert_eq!(refused("if ! grep -q x f; then cd a; fi"), None);
}

/// bash reads a `!` after `time` and its options as negation: the command after it is checked
/// as the command, and a move there is refused like `! cd a`.
#[test]
fn a_bang_after_time_negates() {
    for text in ["time -p ! cd a", "time -p -- ! cd a"] {
        let why = refused(text).unwrap_or_else(|| panic!("{text} was read"));
        assert!(why.contains("after `!`"), "{text}: {why}");
    }
    for text in [
        "time ! cd a",
        "time -p ! trap '. tools/go.sh' DEBUG",
        "time -p ! alias src=.",
        "time -p ! shopt -s expand_aliases",
        "time -p ! exec sh x",
        "time -p ! set +e",
        "true | time -p ! grep -q x f",
        "! time -p ! grep -q x f",
    ] {
        assert!(refused(text).is_some(), "{text} was read");
    }
    assert_eq!(refused("time -p ! grep -q x f"), None);
    assert_eq!(moves("time -p ! grep -q x f"), [Command, End]);
}
