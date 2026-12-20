//! Loops, `case`, groups and functions, commands that change how later ones run, quoted
//! keywords, and PowerShell and cmd scripts.

use super::*;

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

/// A quoted path is the program the same path names unquoted (#665). A quoted name without a
/// `/` (a keyword, a builtin, a move) and a quoted word that expands stay refused.
#[test]
fn a_quoted_path_names_a_program() {
    for text in [
        "\"./tools/x.sh\"",
        "'./tools/x.sh' --flag",
        "\"tools/x.sh\" a",
        // Quoted and unquoted parts joined: the same path (#946's review).
        "\"./tools/\"x.sh",
        "./\"tools\"/x.sh",
    ] {
        assert_eq!(refused(text), None, "{text}");
    }
    for text in [
        "\"cd\" tools",
        "'eval' x",
        "\"$D/x.sh\"",
        "\"./tools/$X.sh\"",
        // A glob outside the quotes: bash matches it against file names.
        "\"./tools/\"*.sh",
        "\"./tools/x\"?.sh",
        // A backslash in quotes, and ANSI-C and locale quoting (#946's review).
        "\"./tools/x\\\\.sh\"",
        "\"./tools/x\\.sh\"",
        "'./tools/x\\.sh'",
        "$'./tools/x\\x2esh'",
        "$\"./tools/x.sh\"",
    ] {
        assert!(refused(text).is_some(), "{text}");
    }
}
