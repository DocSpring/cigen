//! #529 (4): a variable written to `$GITHUB_ENV` that makes an interpreter load code is read
//! as the same variable set in a step: a library directory in the project (`PERL5OPT=-Itools`,
//! `-Mlib=tools`, `PERL5LIB`, `RUBYOPT`, `NODE_OPTIONS=--require ./x`) is refused. A module by
//! name (`-Mstrict`) loads from `@INC`, which holds no project directory unless one of those
//! adds it, so it's read.

use super::{moves, refused};

/// The line that writes `assignment` to `$GITHUB_ENV`.
fn written(assignment: &str) -> String {
    format!("echo \"{assignment}\" >> \"$GITHUB_ENV\"")
}

#[test]
fn an_interpreters_library_directory_in_the_project_is_refused() {
    for assignment in [
        "PERL5OPT=-Itools",
        "PERL5OPT=-Mlib=tools",
        "PERL5LIB=tools",
        "PERLLIB=tools",
        "RUBYOPT=-Itools",
        "RUBYLIB=tools",
        "NODE_OPTIONS=--require ./tools/hook.js",
        "PERL_USE_UNSAFE_INC=1",
    ] {
        let text = written(assignment);
        assert!(
            refused(&text).is_some(),
            "{text} was read: {:?}",
            moves(&text)
        );
    }
}

#[test]
fn a_module_by_name_or_a_system_directory_is_read() {
    for assignment in [
        "PERL5OPT=-Mstrict",
        "PERL5OPT=-I/usr/share/perl5",
        "RUBYOPT=-W0",
    ] {
        let text = written(assignment);
        assert_eq!(refused(&text), None, "{text}: {:?}", moves(&text));
    }
}

#[test]
fn perls_unsafe_inc_is_refused_inline_too() {
    let text = "PERL_USE_UNSAFE_INC=1 perl -Mx -e1";
    assert!(
        refused(text).is_some(),
        "{text} was read: {:?}",
        moves(text)
    );
}
