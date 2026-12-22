use super::*;
use Move::*;

fn moves(text: &str) -> Vec<Move> {
    strict_moves(text, false, &Rules::default())
}

/// What the grammar refuses, or None when it reads all of `text`.
fn refused(text: &str) -> Option<String> {
    match moves(text).as_slice() {
        [Unreadable(why)] => Some(why.clone()),
        _ => None,
    }
}

#[test]
fn reads_lists_ifs_and_subshells() {
    assert_eq!(
        moves("set -e\ncd a && make || echo no; (cd b)"),
        [
            Errexit(true),
            End,
            Cd("a".into()),
            And,
            Command,
            Or,
            Command,
            End,
            Open,
            Cd("b".into()),
            Close,
            End
        ]
    );
    assert_eq!(
        moves("if [ -n \"$X\" ]; then cd a; elif test -d b\nthen cd b; else exit 1; fi > log"),
        [
            If,
            Command,
            End,
            Then,
            Cd("a".into()),
            End,
            Elif,
            Command,
            End,
            Then,
            Cd("b".into()),
            End,
            Else,
            Exit,
            End,
            Fi,
            End
        ]
    );
    assert_eq!(
        moves("pushd tools > /dev/null && cargo test 2>&1 | tee out && popd"),
        [Push("tools".into()), And, Command, And, Pop, End]
    );
}

#[test]
fn reads_the_root_as_a_substitution_or_the_workspace() {
    assert_eq!(
        moves("cd \"$(git rev-parse --show-toplevel)/tools\""),
        [Cd(format!("{}/tools", super::super::ROOT)), End]
    );
    assert_eq!(
        moves("cd ${{ github.workspace }}/tools"),
        [Cd(format!("{}/tools", super::super::ROOT)), End]
    );
}

#[test]
fn an_expansion_in_an_argument_is_read_but_not_placed() {
    assert_eq!(
        moves("cd a && echo \"$(rustup show | cut -d' ' -f1)\" $X ${Y} $?"),
        [Cd("a".into()), And, Command, End]
    );
    assert_eq!(moves("cd \"$D\""), [Cd("$D".into()), End]);
    // Printing a path built from a variable opens nothing; an assignment only stores it. A write
    // to one may be outside the project (#410).
    assert!(refused("cd a; echo x > \"$D/out\"").is_some_and(|why| why.contains("outside")));
    for text in ["cd a; echo \"$D/x\"", "cd a; P=$D/x"] {
        assert_eq!(refused(text), None, "{text}");
    }
}

#[test]
fn refuses_what_it_doesnt_read() {
    for (text, why) in [
        ("cd a; for x in 1; do cd b; done", "inside a loop"),
        ("cd a; cat <<EOF\nx\nEOF", "a here-doc"),
        ("cd a; cat <<-'EOF'\n\tx\n\tEOF", "a here-doc"),
        ("cd a; echo x\r", "a carriage return"),
        ("cd a; echo $[1+2]", "an arithmetic `$[ ]`"),
        ("cd a;\u{a0}cd b", "whitespace other than"),
        ("cd a; echo x\u{b}cd b", "whitespace other than"),
        (
            "cd a; D=$X; sh ./$D/build.sh",
            "a path built from a variable",
        ),
        ("cd a; sh \"$D\"/build.sh", "a path built from a variable"),
        ("cd a; cat x/$(echo y)", "a path built from a variable"),
        // A substitution's commands are read as the step's own.
        ("cd a; X=$(cat ./$D/f)", "a path built from a variable"),
        ("cd a; echo \"$(cat $D/f)\"", "a path built from a variable"),
        ("cd a; cat `cat ${D}/f`", "a path built from a variable"),
        ("cd a; cat < \"$D/f\"", "a path built from a variable"),
        (
            "cd a; while read -r x; do :; done < $D/f",
            "a path built from a variable",
        ),
        (
            "cd a; echo x > \"$(cat $D/f)\"",
            "a path built from a variable",
        ),
        ("cd a; cat <<< x", "a here-string"),
        ("cd a; diff <(ls) b", "a process substitution"),
        ("cd a & wait", "a move or `exit` sent to the background"),
        ("cd a | cat", "a pipe beside a move"),
        ("echo x | cd a", "a move, `set` or `exit` in a pipeline"),
        ("! cd a", "after `!`"),
        ("! (cd a)", "a subshell in a pipeline or after `!`"),
        ("cd a; echo \"x\\\ny\"", "a backslash in double quotes"),
        ("cd a; echo 'never", "a quote that never closes"),
        ("cd a; echo ${X:=y}", "an operator"),
        ("cd a; echo $((x + 2))", "an arithmetic expansion"),
        (
            "cd a; echo $(case x in y) z;; esac)",
            "a command substitution",
        ),
        ("cd a; echo ${{ matrix.x }}", "an expression other than"),
        ("cd a; $X", "a command word cigen can't read"),
        ("cd a; set $FLAGS", "`set` with an expansion"),
        ("cd a; make $ARGS", "another command's directory option"),
        ("cd a; pushd +1", "a move cigen doesn't follow"),
        ("cd a b", "a move cigen doesn't follow"),
        ("if true; then cd a", "an `if` cigen can't read"),
        ("cd a; then", "out of place"),
        ("(cd a", "a subshell that never ends"),
        ("cd a; )", "out of place"),
        ("cd a &&", "a command cigen can't read"),
        ("cd a; f() (cd b)", "a function"),
        (
            "cd a; X=$(cd b; pwd)",
            "a quoted command that changes directory",
        ),
        ("cd a; CDPATH=b", "a variable `cd` reads"),
        ("cd a; declare -n ref=HOME", "a variable `cd` reads"),
    ] {
        let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
        assert!(got.contains(why), "{text}: {got}");
    }
}

/// A command word that expands names a program cigen can't see, piped or not (#126's
/// eleventh review): it may be a script.
#[test]
fn a_piped_command_word_that_expands_is_refused() {
    for text in ["cd a; echo | $SUDO tee x", "$S | cat", "echo x | $S"] {
        assert!(refused(text).is_some(), "{text}: {:?}", moves(text));
    }
}

#[test]
fn the_line_in_a_refusal_is_cut_short() {
    let long = format!("for x in {}; do cd a; done", "y ".repeat(40));
    let why = refused(&long).expect("refused");
    assert!(why.ends_with("…`)"), "{why}");
}

mod build_files;
mod checksums;
mod counters;
mod downloaders;
mod env_file_options;
mod expansions;
mod grammar;
mod hints;
mod image_references;
mod literals;
mod negation;
mod piped_checksums;
mod plain_braces;
mod pnpm_exec;
mod positional;
mod proven;
mod pytest_expressions;
mod review12;
mod review13;
mod review293;
mod review347;
mod review350;
mod review350_etc;
mod review401;
mod review401b;
mod review401c;
mod review431;
mod review434;
mod review499;
mod review8;
mod scripts;
mod spellings;
mod system_files;
mod unmodelled;
mod windows;
mod written_folders;
