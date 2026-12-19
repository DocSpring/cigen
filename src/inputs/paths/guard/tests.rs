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

/// Whether the strict grammar reads all of `text` once it's normalized, as a step's text is.
fn reads(text: &str) -> bool {
    use super::super::moves::Move;
    let moves = super::super::strict::strict_moves(
        &normalize(text, false),
        false,
        &super::super::Rules::default(),
    );
    !matches!(moves.as_slice(), [Move::Unreadable(_)])
}

#[test]
fn an_apostrophe_in_a_comment_or_double_quotes_doesnt_stop_joining() {
    // #794: the apostrophe opened no quote, so the lines after it are joined.
    let commented = "cd x\n# the engine's part\ncargo build \\\n  --bin a\n";
    assert_eq!(
        normalize(commented, false),
        "cd x\n# the engine's part\ncargo build   --bin a\n"
    );
    assert!(reads(commented));
    let quoted = "echo \"it's\" && make \\\n  all\n";
    assert_eq!(normalize(quoted, false), "echo \"it's\" && make   all\n");
    assert!(reads(quoted));
    // Escapes in double quotes, and a continuation inside them.
    assert_eq!(
        normalize("echo \"a\\\"'b\\\\\" \\\nc", false),
        "echo \"a\\\"'b\\\\\" c"
    );
    assert_eq!(normalize("echo \"a \\\nb\"", false), "echo \"a b\"");
    // `#` inside a word isn't a comment, and a comment's last backslash continues nothing.
    assert_eq!(normalize("echo a#it's \\\nb'", false), "echo a#it's \\\nb'");
    assert_eq!(normalize("# a \\\nmake", false), "# a \\\nmake");
    assert_eq!(
        normalize("x # it's\nmake \\\nall", false),
        "x # it's\nmake all"
    );
}

#[test]
fn a_continuation_inside_single_quotes_stays_literal() {
    assert_eq!(normalize("echo 'a \\\nb'", false), "echo 'a \\\nb'");
    assert_eq!(
        normalize("echo \"it's\" 'x \\\ny'", false),
        "echo \"it's\" 'x \\\ny'"
    );
}

#[test]
fn text_the_joiner_doesnt_model_stays_unjoined_and_refused() {
    // ANSI-C quotes, where `\'` escapes, and a here-doc's body.
    let ansi = "echo $'it\\'s' \\\nmake\n";
    assert_eq!(normalize(ansi, false), ansi);
    assert!(!reads(ansi));
    let heredoc = "cat <<EOF\nit's\nEOF\nmake \\\n  all\n";
    assert_eq!(normalize(heredoc, false), heredoc);
    // A `case` in a command substitution, whose `)` the joiner doesn't pair.
    let case = "echo \"$(case $x in a) echo \"'\";; esac)\" \\\nb";
    assert_eq!(normalize(case, false), case);
}

#[test]
fn a_command_substitution_quotes_afresh_inside_double_quotes() {
    // Inside `"$(…)"` and `"`…`"`, a quote opens a quote again, and the continuation after the
    // closing `"` is joined.
    assert_eq!(
        normalize("echo \"$(echo ')')\" \\\nb", false),
        "echo \"$(echo ')')\" b"
    );
    assert_eq!(
        normalize("echo \"`echo \"'\"`\" \\\nb", false),
        "echo \"`echo \"'\"`\" b"
    );
    assert_eq!(
        normalize("echo \"$( (cd a) )\" \\\nb", false),
        "echo \"$( (cd a) )\" b"
    );
    // A single-quoted continuation inside one stays literal.
    let inside = "echo \"$(echo 'a \\\nb')\"";
    assert_eq!(normalize(inside, false), inside);
}

#[test]
fn the_substitutions_edges_are_read_exactly_or_stop_joining() {
    let joined = |text: &str, want: &str| assert_eq!(normalize(text, false), want, "{text:?}");
    let unjoined = |text: &str| assert_eq!(normalize(text, false), text, "{text:?}");
    // Arithmetic, whose parens pair up.
    joined("echo $(( 1 + 2 )) \\\nb", "echo $(( 1 + 2 )) b");
    joined("echo $(( a )) \\\n", "echo $(( a )) ");
    // A quote inside `${ }`, which the joiner doesn't model; a plain one reads.
    unjoined("echo ${x:-'it'} \\\nb");
    unjoined("echo ${x//\\'/} \\\nb");
    unjoined("echo \"${x:-\"a\"}\" \\\nb");
    joined(
        "echo \"${HOME}\" ${x:-a} \\\nb",
        "echo \"${HOME}\" ${x:-a} b",
    );
    // A comment inside `$( )` runs to the line's end.
    joined("echo $(foo # it's\n) \\\nb", "echo $(foo # it's\n) b");
    // An escaped `$(` or backtick opens nothing, outside quotes or in them.
    unjoined("echo \\$( 'x \\\ny'");
    unjoined("echo \\` 'x \\\ny'");
    unjoined("echo \"\\$(\" 'x \\\ny'");
    unjoined("echo \"\\`\" 'x \\\ny'");
    // A backtick inside `$( )`, and `$( )` inside backticks.
    joined("echo $(a `b` c) \\\nd", "echo $(a `b` c) d");
    joined("echo `a $(b) c` \\\nd", "echo `a $(b) c` d");
    // A `)` inside double quotes inside `$( )` closes nothing.
    joined("echo $(echo \")\") \\\nb", "echo $(echo \")\") b");
    // Inside `"$( )"`, past a nested `( )`, a quote still opens a quote.
    unjoined("echo \"$( (cd a) && echo 'x \\\ny' )\"");
}

/// A move word inside a longer word, a URL or a path isn't a command (#941).
#[test]
fn a_move_word_inside_a_url_or_path_passes() {
    for text in [
        "echo https://example.com/my-cd-tool",
        "ls build/my-cd-tool",
        "echo /opt/source-files",
        "echo /opt/source/files",
        "sh tools/cd.sh",
        "echo x.eval",
        "ls build/call-sites",
    ] {
        assert!(!fires(text), "{text}");
    }
}

/// Each character the shell may put before or after a command word still sets one apart
/// (#941): the guard reads the raw text, before the grammar.
#[test]
fn each_boundary_of_a_move_word_still_counts() {
    let before = [
        "", " ", "\t", "\n", ";", "&", "|", "(", ")", "{", "}", "`", "!", "\"", "'", "=", "<", "/",
        "\\", ",",
    ];
    for left in before {
        let text = format!("x{left}cd tools");
        let text = if left.is_empty() {
            "cd tools".to_string()
        } else {
            text
        };
        assert!(MOVE_WORD.is_match(&text), "before: {text:?}");
    }
    let after = [
        "", " ", "\t", "\n", ";", "&", "|", ")", "}", "`", "\"", "'", "<", ">", "(", "\\", ",", "{",
    ];
    for right in after {
        let text = format!("x; cd{right}");
        assert!(MOVE_WORD.is_match(&text), "after: {text:?}");
    }
    // Through the whole guard: an alias skipped, a continued line, brace expansion.
    for text in ["x;\\cd tools", "cd\\\n  tools", "{,cd} tools", "{cd,x}"] {
        assert!(fires(text), "{text:?}");
    }
    for word in ["x-cd tools", "x.cd tools", "x; cd-x", "x; cd.x", "x; cd/x"] {
        assert!(!MOVE_WORD.is_match(word), "{word:?}");
    }
}
