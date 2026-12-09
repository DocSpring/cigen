//! `set --` sets the positional parameters, which are data (#553).

use super::{Move, moves, refused};

#[test]
fn set_with_words_after_dash_dash_is_read() {
    for text in [
        "set -- tests/*.rs",
        "set -- a b c",
        "set -eu -- -x -o functrace",
        "set --",
    ] {
        assert_eq!(refused(text), None, "{text}");
    }
}

#[test]
fn a_word_after_dash_dash_is_no_option() {
    // `-e` there is a parameter: errexit stays as it was.
    assert_eq!(moves("set -- -e"), [Move::Command, Move::End]);
    assert_eq!(moves("set -e -- x"), [Move::Errexit(true), Move::End]);
}

#[test]
fn an_expansion_after_dash_dash_is_still_refused() {
    for text in ["set -- $(sh gen.sh)", "set -- \"$X\"", "set -- a `ls`"] {
        let why = refused(text).expect(text);
        assert!(why.starts_with("`set` with an expansion"), "{text}: {why}");
    }
}

#[test]
fn a_parameter_set_there_is_a_value_cigen_cant_see() {
    let why = refused("set -- tools/check.sh; sh \"$1\"").expect("runs $1");
    assert!(!why.contains("`set`"), "{why}");
}
