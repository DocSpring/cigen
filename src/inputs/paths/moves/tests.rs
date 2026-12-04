use super::super::shell::shell_tokens;
use super::*;

fn moves_in(text: &str, windows: bool) -> Vec<Move> {
    cd_moves(&shell_tokens(text, windows), windows)
}

fn moves(text: &str) -> Vec<Move> {
    moves_in(text, false)
}

fn cd(target: &str) -> Move {
    Move::Cd(target.to_string())
}

fn lost(text: &str) -> Move {
    Move::Lost(text.to_string())
}

use Move::{And, Command, End, Exit, Or};

#[test]
fn a_list_gives_its_commands_and_operators() {
    assert_eq!(
        moves("cd tools\nsh check.sh"),
        [cd("tools"), End, Command, End]
    );
    assert_eq!(moves("cd tools || exit 1"), [cd("tools"), Or, Exit, End]);
    assert_eq!(moves("cd -P a; cd -L -- b"), [cd("a"), End, cd("b"), End]);
    assert_eq!(moves("cd"), [cd("~"), End]);
    assert_eq!(moves("cd -"), [Move::Back, End]);
    assert_eq!(
        moves("test -d app && cd app"),
        [Command, And, cd("app"), End]
    );
}

#[test]
fn if_and_errexit_are_events() {
    assert_eq!(
        moves("if [ -n \"$X\" ]; then cd src; elif cd lib; then :; else cd .; fi"),
        [
            Move::If,
            Command,
            End,
            Move::Then,
            cd("src"),
            End,
            Move::Elif,
            cd("lib"),
            End,
            Move::Then,
            Command,
            End,
            Move::Else,
            cd("."),
            End,
            Move::Fi,
            End
        ]
    );
    assert_eq!(
        moves("set +e; set -o errexit; set +o errexit"),
        [
            Move::Errexit(false),
            End,
            Move::Errexit(true),
            End,
            Move::Errexit(false),
            End
        ]
    );
}

#[test]
fn pushd_popd_and_subshells_are_followed() {
    assert_eq!(
        moves("pushd ./web > /dev/null; popd >/dev/null 2>&1"),
        [Move::Push("./web".into()), End, Move::Pop, End]
    );
    assert_eq!(
        moves("(cd \"a b\")"),
        [Move::Open, cd("a b"), Move::Close, End]
    );
}

#[test]
fn the_shell_reads_comments_and_continued_lines() {
    assert_eq!(
        moves("# cd somewhere\ncd a && \\\n  sh x.sh # then cd back"),
        [cd("a"), And, Command, End]
    );
    assert_eq!(
        moves("case \"$(uname)\" in\n  Linux) os=linux ;;\n  (*) os=other ;;\nesac\ncd tools")
            .last(),
        Some(&End)
    );
    assert!(
        moves("case \"$(uname)\" in\n  Linux) os=linux ;;\n  (*) os=other ;;\nesac\ncd tools")
            .contains(&cd("tools"))
    );
}

#[test]
fn moves_outside_what_cigen_models_are_lost() {
    for (text, written) in [
        ("bash -c 'cd a && sh x.sh'", "cd a && sh x.sh"),
        ("sh -c \"cd a; sh x.sh\"", "cd a; sh x.sh"),
        ("x=$(cd a && sh x.sh)", "x=$(cd a && sh x.sh)"),
        ("y=`cd a; pwd`", "y=`cd a; pwd`"),
        ("cd a | cat", "cd a"),
        ("ls | cd a", "cd a"),
        ("cd a & wait", "cd a"),
        ("cd src && echo bg &", "cd src"),
        ("for i in 1 2; do cd ..; done", "cd .."),
        ("while true; do cd ..; done", "cd .."),
        ("until false; do cd ..; done", "cd .."),
        ("f() { cd ..; }", "cd .."),
        ("function f { cd ..; }", "cd .."),
        ("case $X in a) cd tools ;; esac", "cd tools"),
        ("{ cd a; }", "cd a"),
        ("alias go='cd tools'", "go=cd tools"),
        ("CDPATH=tools cd sub", "CDPATH=tools"),
        ("export CDPATH=tools", "CDPATH=tools"),
        (". ./tools/enter.sh", ". ./tools/enter.sh"),
        ("source tools/enter.sh", "source tools/enter.sh"),
        ("env -C tools sh check.sh", "env -C tools sh check.sh"),
        ("make -C tools", "make -C tools"),
        ("make --directory=tools", "make --directory=tools"),
        ("git -C tools status", "git -C tools status"),
        ("pushd", "pushd"),
        ("pushd -n a", "pushd -n a"),
        ("pushd +1", "pushd +1"),
        ("popd -n", "popd -n"),
        ("cd a b", "cd a b"),
        ("echo cd is fine", "cd"),
    ] {
        assert_eq!(moves(text).last(), Some(&lost(written)), "{text}");
    }
    assert_eq!(
        moves_in("Set-Location tools", true),
        [lost("Set-Location tools")]
    );
    assert_eq!(
        moves_in("CD tools\\sub; cd /d C:\\x", true),
        [cd("tools/sub"), End, cd("C:/x"), End]
    );
}

#[test]
fn sourcing_a_home_or_absolute_script_is_fine() {
    let only_commands = |text: &str| moves(text).iter().all(|step| matches!(step, Command | End));
    assert!(only_commands(
        ". ~/.cargo/env; source $HOME/.nvm/nvm.sh; source /etc/profile"
    ));
    assert!(only_commands("git commit -C HEAD; make test"));
}
