use super::*;
use Move::*;

fn moves(text: &str) -> Vec<Move> {
    strict_moves(text, false, true, &Rules::default())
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
        moves("cd a && rustup update \"$(rustup show | cut -d' ' -f1)\" $X ${Y} $?"),
        [Cd("a".into()), And, Command, End]
    );
    assert_eq!(moves("cd \"$D\""), [Cd("$D".into()), End]);
}

#[test]
fn refuses_what_it_doesnt_read() {
    for (text, why) in [
        ("cd a; for x in 1; do :; done", "a loop"),
        ("cd a; cat <<EOF\nx\nEOF", "a here-doc"),
        ("cd a; cat <<< x", "a here-string"),
        ("cd a; diff <(ls) b", "a process substitution"),
        ("cd a & wait", "a list sent to the background"),
        ("cd a | cat", "a pipe beside a move"),
        ("echo x | cd a", "a move, `set` or `exit` in a pipeline"),
        ("! cd a", "after `!`"),
        ("! (cd a)", "a subshell in a pipeline or after `!`"),
        ("cd a; echo \"x\\\"y\"", "a backslash in double quotes"),
        ("cd a; echo 'a$b'", "in single quotes"),
        ("cd a; echo 'never", "a quote that never closes"),
        ("cd a; echo ${X:-y}", "an operator"),
        ("cd a; echo $((1 + 2))", "an arithmetic expansion"),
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

#[test]
fn a_piped_command_word_expands_only_with_subshell_pipes() {
    let text = "cd a; echo | $SUDO tee x";
    assert_eq!(moves(text).last(), Some(&End));
    let without = strict_moves(text, false, false, &Rules::default());
    assert!(matches!(without.as_slice(), [Unreadable(_)]), "{without:?}");
}

#[test]
fn windows_reads_backslashes_as_separators() {
    assert_eq!(
        strict_moves("CD tools\\sub", true, false, &Rules::default()),
        [Cd("tools/sub".into()), End]
    );
    let script = strict_moves("cd a; ./x.ps1", true, false, &Rules::default());
    assert!(matches!(script.as_slice(), [Unreadable(_)]), "{script:?}");
}

#[test]
fn the_line_in_a_refusal_is_cut_short() {
    let long = format!("cd a; for x in {}; do :; done", "y ".repeat(40));
    let why = refused(&long).expect("refused");
    assert!(why.ends_with("…`)"), "{why}");
}
