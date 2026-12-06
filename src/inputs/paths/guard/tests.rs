use super::words::command_words;
use super::*;

fn fires(text: &str) -> bool {
    may_change_directory(&normalize(text, false), true).is_some()
}

#[test]
fn continued_lines_are_joined_outside_single_quotes() {
    assert_eq!(normalize("c\\\nd tools", false), "cd tools");
    assert_eq!(normalize("echo 'a\\\nb'", false), "echo 'a\\\nb'");
    assert_eq!(normalize("echo \\\\\ncd", false), "echo \\\\\ncd");
    assert_eq!(normalize("cat \\<<EOF", true), "cat <<EOF");
    assert_eq!(normalize("cat \\<<EOF", false), "cat \\<<EOF");
    // A CircleCI template is a value, not a here-doc; an escaped one is the shell's `<<`.
    assert_eq!(
        normalize("echo << pipeline.parameters.e >> x", true),
        "echo ${CIGEN_TEMPLATE} x"
    );
    assert_eq!(
        normalize("<<parameters.cmd>> a", true),
        "${CIGEN_TEMPLATE} a"
    );
    // cigen's own command parameters are templates on GitHub too.
    assert_eq!(
        normalize("echo << parameters.dir >>", false),
        "echo ${CIGEN_TEMPLATE}"
    );
    assert_eq!(
        normalize("cat \\<< parameters.x >>", true),
        "cat << parameters.x >>"
    );
}

#[test]
fn what_may_move_fires() {
    for text in [
        "cd tools",
        "c'd' tools",
        "\"c\"d tools",
        "x; pushd a",
        "Set-Location a",
        "eval \"$x\"",
        ". ./env.sh",
        "$'\\x63d' a",
        "source /dev/stdin <<< x",
        "make -C tools",
        "git -C tools status",
        "docker run -w /src image",
        "env -iC tools sh",
        "$GO tools",
        "\"$GO\" tools",
        "a && ${{ matrix.cmd }} tools",
        "<< parameters.cmd >> tools",
        "c? tools",
        "[c]d tools",
        "{c,}d tools",
        "time -p $GO tools",
        "if true; then $GO tools; fi",
        "CDPATH=tools",
        "HOME=/x",
        "export HOME",
        "./x.ps1",
    ] {
        assert!(fires(text), "{text}");
    }
}

#[test]
fn what_cant_move_passes() {
    for text in [
        "cargo test --workspace",
        "echo \"$HOME/.cache\" ${HOME} $CARGO_HOME",
        "sed 's/\\(a\\)/\\1/' file",
        "docker build -t image .",
        "grep -w word file",
        "\"$HOME/bin/tool\" --flag",
        "echo x | $SUDO tee file",
        "printf '\\143d tools' | sh",
        "cat <<'EOF' > notes\ndon't\nEOF\necho done",
        "# don't\necho \"it's\"",
        "x=$(git rev-parse HEAD); echo \"$x\"",
        "env $SUDO rm -f file",
    ] {
        assert!(!fires(text), "{text}");
    }
}

#[test]
fn a_pipe_is_a_subshell_only_when_the_shell_says_so() {
    let text = "echo x | $GO tools";
    assert!(may_change_directory(text, true).is_none());
    assert!(may_change_directory(text, false).is_some());
    // `||` isn't a pipe.
    assert!(may_change_directory("false || $GO tools", true).is_some());
}

#[test]
fn a_here_doc_that_never_ends_or_an_open_quote_is_read_blind() {
    // Read blind, the quoted `$GO` is a command word after `;`.
    assert_eq!(command_words("echo 'a; $GO b", true), ["echo", "$GO"]);
    assert_eq!(
        command_words("cat <<EOF\nx\n$GO b", true),
        ["cat", "x", "$GO"]
    );
    // Read with quotes, it's part of an argument.
    assert_eq!(command_words("echo 'a; $GO b'", true), ["echo"]);
    assert_eq!(
        command_words("cat <<-EOF\n$GO b\n\tEOF\nls", true),
        ["cat", "ls"]
    );
}

#[test]
fn globs_and_braces_match_only_names_that_move() {
    assert!(glob_matches("c?", "cd"));
    assert!(glob_matches("[!x]d", "cd"));
    assert!(glob_matches("*", "eval"));
    assert!(!glob_matches("cigen-*", "cd"));
    assert_eq!(braces("{c,}d"), ["cd", "d"]);
    assert_eq!(braces("x"), ["x"]);
}

#[test]
fn a_refusal_shows_each_template_as_the_step_wrote_it() {
    use super::templates_restored;
    let text = "echo << pipeline.parameters.a >>\nsh x<<parameters.b>>";
    assert_eq!(
        templates_restored(text, "no (`sh x<<#1>>`) or (`<<#0>>`, `<<#9>>`)"),
        "no (`sh x<<parameters.b>>`) or (`<< pipeline.parameters.a >>`, `<< … >>`)"
    );
}
