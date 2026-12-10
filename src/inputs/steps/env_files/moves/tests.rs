use super::moves;

fn found(text: &str) -> Vec<String> {
    moves(text, false).unwrap_or_else(|| panic!("a computed move in {text}"))
}

#[test]
fn finds_each_spelling_of_a_move() {
    assert_eq!(
        found("cd sub; sh ../tools/b.sh && make -C lib --directory=x -Cy"),
        ["sub", "lib", "x", "y"]
    );
    assert_eq!(found(r#"{"s": "cd pkg && sh ../tools/n.sh"}"#), ["pkg"]);
    assert_eq!(found("npm --prefix web run a"), ["web"]);
    assert_eq!(
        found("cd -P a; cd -- b; cd -L -e c; pushd -n d"),
        ["a", "b", "c", "d"]
    );
    assert_eq!(found("cd \"su\"b"), ["sub"]);
    assert!(found("cd").is_empty());
    assert!(found("cd -").is_empty());
}

/// Each runner the review found (#556 round 6): a literal value moves for any program.
#[test]
fn a_literal_option_moves_for_any_program() {
    for (text, dir) in [
        ("mise -C sub exec -- sh ../tools/b.sh", "sub"),
        ("mise --cd sub exec -- sh ../tools/b.sh", "sub"),
        ("uv --directory sub run sh ../tools/b.sh", "sub"),
        ("uv run --directory sub sh ../tools/b.sh", "sub"),
        ("uv run --directory=sub sh ../tools/b.sh", "sub"),
        ("poetry -C sub run sh ../tools/b.sh", "sub"),
        ("poetry --directory sub run sh ../tools/b.sh", "sub"),
        ("npx --prefix sub sh ../tools/b.sh", "sub"),
        ("env --chdir=sub sh ../tools/b.sh", "sub"),
        ("env --chdir sub sh ../tools/b.sh", "sub"),
        ("sudo -D sub sh ../tools/b.sh", "sub"),
        ("deno task --cwd sub b", "sub"),
        ("corepack pnpm -C sub exec sh ../tools/b.sh", "sub"),
        ("tar -xzf a.tgz -C out", "out"),
    ] {
        assert_eq!(found(text), [dir], "{text}");
    }
    // `-D` is a directory only to sudo.
    assert!(found("cmake -D X=1 .").is_empty());
}

#[test]
fn a_computed_option_refuses_but_for_a_known_non_mover() {
    assert!(found("tar -xzf a.tgz -C $(TMP)").is_empty());
    assert!(found("$(PROMU) build --prefix $(PREFIX)").is_empty());
    for text in [
        "make -C $(SUB)",
        "uv --directory \"$D\" run x",
        "env --chdir=$D sh b.sh",
        "sudo -D \"$D\" sh b.sh",
    ] {
        assert_eq!(moves(text, false), None, "{text}");
    }
}

#[test]
fn where_the_command_runs_is_here() {
    assert_eq!(
        moves("\"lint\": \"cd $INIT_CWD && eslint\"", true),
        Some(vec![".".to_string()])
    );
    assert_eq!(found("cd \"$PWD/sub\""), ["./sub"]);
    assert_eq!(found("cd ${PWD}/a; cd $(CURDIR)/b"), ["./a", "./b"]);
    assert_eq!(moves("cd \"$PWD_OLD/sub\"", false), None);
}

/// Every variable is computed, however the text assigns it: its value may come from the job's
/// environment, a sourced file, `read`, a loop or make's command line (#556 round 6).
#[test]
fn a_computed_move_is_none() {
    for text in [
        "cd \"$D\"",
        "D=sub; cd \"$D\"",
        "[ -n \"$D\" ] || D=sub\ncd \"$D\"",
        "for D in other; do cd \"$D\"; done",
        "UI_PATH = web/ui\nt:\n\tcd $(UI_PATH) && pnpm i",
        "D ?= sub\nall:\n\tcd $(D) && sh ../tools/b.sh",
        "cd \"$(git rev-parse --show-toplevel)/sub\"",
        "cd \"$OLDPWD\"/sub",
        "cd `pwd`/sub",
        "pushd \"$DIR\"",
        "cd -P \"$D\"",
    ] {
        assert_eq!(moves(text, false), None, "{text}");
    }
}

/// #556 round 7: a computed option value refuses for any program but a known non-mover, and
/// `$PWD` and `$INIT_CWD` are trusted only where they hold where the command runs.
#[test]
fn a_computed_value_refuses_off_the_list_and_here_only_in_context() {
    for text in [
        "start-stop-daemon --start --chdir \"$D\" --startas /bin/sh -- ../tools/b.sh",
        "\"lint\": \"cd $INIT_CWD/sub && make s\"",
        "PWD=other; cd \"$PWD\"",
        "export INIT_CWD=other\ncd $INIT_CWD",
        "cd ~/work/r/r/sub && make s",
        "cd ~",
        "$(MAKE) -C $(SUB) s",
    ] {
        assert_eq!(moves(text, false), None, "{text}");
    }
    assert_eq!(moves("export INIT_CWD=other\ncd $INIT_CWD", true), None);
    for text in [
        "tar -xzf a.tgz -C \"$T\"",
        "$(PROMU) build --prefix $(PREFIX)",
        "cmake --install . --prefix \"$P\"",
    ] {
        assert_eq!(moves(text, false), Some(Vec::new()), "{text}");
    }
}
