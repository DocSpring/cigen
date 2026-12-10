use super::moves;

fn found(text: &str) -> Vec<String> {
    moves(text).expect("no computed move")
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
    assert!(found("cd").is_empty());
    assert!(found("cd -").is_empty());
}

#[test]
fn an_option_moves_only_for_a_program_that_moves_by_it() {
    assert!(found("tar -xzf a.tgz -C $(TMP)").is_empty());
    assert!(found("$(PROMU) build --prefix $(PREFIX)").is_empty());
    assert_eq!(found("git -C sub status"), ["sub"]);
}

#[test]
fn a_variable_takes_each_literal_value_the_text_assigns() {
    assert_eq!(found("D=sub; cd \"$D\""), ["sub"]);
    assert_eq!(
        found("UI_PATH = web/ui\nt:\n\tcd $(UI_PATH) && pnpm i"),
        ["web/ui"]
    );
    assert_eq!(found("D=a\nif x; then D=b; fi\ncd ${D}/c"), ["a/c", "b/c"]);
    assert_eq!(found("\"lint\": \"cd $INIT_CWD && eslint\""), ["."]);
    assert_eq!(found("cd \"$PWD/sub\""), ["./sub"]);
}

#[test]
fn a_computed_move_is_none() {
    for text in [
        "cd \"$D\"",
        "D=$(mktemp -d); cd \"$D\"",
        "cd \"$(git rev-parse --show-toplevel)/sub\"",
        "for d in sub; do (cd \"$d\" && make); done",
        "cd \"$OLDPWD\"/sub",
        "cd $(SUBDIR) && sh ../tools/b.sh",
        "cd `pwd`/sub",
        "pushd \"$DIR\"",
        "make -C $(SUB)",
    ] {
        assert_eq!(moves(text), None, "{text}");
    }
}
