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
    // Writing to a path built from a variable reads no file; printing one opens nothing; an
    // assignment only stores it.
    for text in [
        "cd a; echo x > \"$D/out\"",
        "cd a; echo \"$D/x\"",
        "cd a; P=$D/x",
    ] {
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
            "cd a; D=tools; sh ./$D/build.sh",
            "a path built from a variable",
        ),
        ("cd a; sh \"$D\"/build.sh", "a path built from a variable"),
        ("cd a; cat x/$(echo y)", "a path built from a variable"),
        ("cd a; X=$(cat ./$D/f)", "a command substitution holding"),
        (
            "cd a; echo \"$(cat $D/f)\"",
            "a command substitution holding",
        ),
        ("cd a; cat `cat ${D}/f`", "a command substitution holding"),
        ("cd a; cat < \"$D/f\"", "a path built from a variable"),
        (
            "cd a; while read -r x; do :; done < $D/f",
            "a path built from a variable",
        ),
        (
            "cd a; echo x > \"$(cat $D/f)\"",
            "a command substitution holding",
        ),
        ("cd a; cat <<< x", "a here-string"),
        ("cd a; diff <(ls) b", "a process substitution"),
        ("cd a & wait", "a move or `exit` sent to the background"),
        ("cd a | cat", "a pipe beside a move"),
        ("echo x | cd a", "a move, `set` or `exit` in a pipeline"),
        ("! cd a", "after `!`"),
        ("! (cd a)", "a subshell in a pipeline or after `!`"),
        ("cd a; echo \"x\\ny\"", "a backslash in double quotes"),
        ("cd a; echo 'never", "a quote that never closes"),
        ("cd a; echo ${X:=y}", "an operator"),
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

/// A command word that expands names a program cigen can't see, piped or not (#126's
/// eleventh review): it may be a script.
#[test]
fn a_piped_command_word_that_expands_is_refused() {
    for text in ["cd a; echo | $SUDO tee x", "$S | cat", "echo x | $S"] {
        assert!(refused(text).is_some(), "{text}: {:?}", moves(text));
    }
}

#[test]
fn windows_reads_backslashes_as_separators() {
    assert_eq!(
        strict_moves("CD tools\\sub", true, &Rules::default()),
        [Cd("tools/sub".into()), End]
    );
    let script = strict_moves("cd a; ./x.ps1", true, &Rules::default());
    assert!(matches!(script.as_slice(), [Unreadable(_)]), "{script:?}");
}

#[test]
fn the_line_in_a_refusal_is_cut_short() {
    let long = format!("for x in {}; do cd a; done", "y ".repeat(40));
    let why = refused(&long).expect("refused");
    assert!(why.ends_with("…`)"), "{why}");
}

#[test]
fn reads_loops_case_groups_and_functions_that_dont_move() {
    for (text, read) in [
        (
            "for f in a \"$B\"; do echo $f; done; cd x",
            vec![Command, End, Cd("x".into()), End],
        ),
        (
            "while read -r line; do echo $line; done < list\ncd x",
            vec![Command, End, Cd("x".into()), End],
        ),
        ("until false; do sleep 1; done", vec![Command, End]),
        (
            "case \"$1\" in a|b) echo ab ;; (*) exit 1 ;; esac; cd x",
            vec![Command, End, Cd("x".into()), End],
        ),
        (
            "{ echo a; echo b; } > log; cd x",
            vec![Command, End, Cd("x".into()), End],
        ),
        (
            "f() {\n  echo hi\n}\nf; cd x",
            vec![Command, End, Command, End, Cd("x".into()), End],
        ),
        (
            "sleep 1 & wait; cd x",
            vec![Command, End, Command, End, Cd("x".into()), End],
        ),
        (
            "[[ -n $X ]] && cd x",
            vec![Command, And, Cd("x".into()), End],
        ),
        (
            "set -euo pipefail; set +x",
            vec![Errexit(true), End, Command, End],
        ),
    ] {
        assert_eq!(moves(text), read, "{text}");
    }
}

#[test]
fn refuses_commands_that_change_how_later_commands_run() {
    for (text, why) in [
        ("shopt -s expand_aliases\nalias go=cd\ngo tools", "`shopt`"),
        ("alias go=cd", "an alias"),
        ("trap 'cd tools' DEBUG", "a `trap`"),
        ("mapfile -C 'cd tools; :' arr < list", "`mapfile`"),
        ("readarray -C f arr < list", "`readarray`"),
        ("fc -s", "`fc`"),
        ("history -s cd", "`history`"),
        ("enable -n cd", "`enable`"),
        ("kill -USR1 $$", "`kill`"),
        ("let x=1", "`let`"),
        ("((x = 1 << 2))", "an arithmetic command"),
        ("echo $((1<<2))", "an arithmetic expansion"),
        ("exec bash", "`exec`"),
        ("command cd tools", "`command`"),
        ("builtin cd tools", "`builtin`"),
        ("source env.sh", "a sourced script"),
        (". env.sh", "a sourced script"),
        ("eval \"$CMD\"", "`eval`"),
        ("set -T", "a `set` option"),
        ("set -o functrace", "a `set -o` option"),
        ("set -eo vi", "a `set -o` option"),
        ("BASH_ENV=env.sh bash x.sh", "a startup file variable"),
        (
            "echo BASH_ENV=env.sh >> \"$GITHUB_ENV\"",
            "a startup file variable",
        ),
        ("echo ENV=env.sh >> $GITHUB_ENV", "a startup file variable"),
        (
            "echo \"X=$Y\" >> \"$GITHUB_ENV\"",
            "a write to `$GITHUB_ENV`",
        ),
        (
            "echo CDPATH=tools >> \"$GITHUB_ENV\"",
            "a variable `cd` reads",
        ),
        ("case x in a) echo ;& esac", "falls through"),
        ("select x in a b; do :; done", "a `select` loop"),
        ("for ((i=0; i<2; i++)); do :; done", "an arithmetic command"),
    ] {
        let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
        assert!(got.contains(why), "{text}: {got}");
    }
}

/// A quoted `fi` is a command name, not the keyword that closes the `if`.
#[test]
fn a_quoted_keyword_isnt_a_keyword() {
    let got = refused("if true; then \"fi\"; fi").expect("refused");
    assert!(got.contains("a command word cigen can't read"), "{got}");
    let got = refused("if true; then cd a; 'fi'; fi").expect("refused");
    assert!(got.contains("a command word cigen can't read"), "{got}");
}

#[test]
fn powershell_and_cmd_scripts_are_read_only_as_one_plain_command() {
    let windows = |text: &str| strict_moves(text, true, &Rules::default());
    assert_eq!(windows("npm test\n"), [Command, End]);
    for text in [
        "& ('Set-Loc'+'ation') tools; bash check.sh",
        ". ./tools/enter.ps1",
        "$ExecutionContext.SessionState.Path.SetLocation('tools')",
        "npm ci\nnpm test",
        "for %%d in (tools) do %%~fd\\..\\check.cmd",
    ] {
        assert!(
            matches!(windows(text).as_slice(), [Unreadable(_)]),
            "{text}: {:?}",
            windows(text)
        );
    }
}

mod expansions;
mod negation;
mod review12;
mod review13;
mod review293;
mod review347;
mod review8;
mod spellings;
