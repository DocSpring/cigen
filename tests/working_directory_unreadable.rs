//! Scripts that may change directory but that the strict grammar doesn't read fully make the
//! job always run: `eval`, `trap`, a `cd` in the command word, a quote that never closes, a
//! here-doc anywhere, a function that moves, and more places than cigen follows. Every script
//! goes through the strict grammar, so one with no move is refused too when it holds what the
//! grammar doesn't read.

mod support;

use support::working_directory::{
    always_runs, always_runs_because, always_runs_warning, block_step, editing_the_script_reruns,
    fixture, step,
};

/// `step` with `command` in single quotes, so YAML keeps it as written.
fn quoted_step(command: &str) -> String {
    step(&format!("'{}'", command.replace('\'', "''")))
}

#[test]
fn eval_trap_and_a_cd_in_the_command_word_always_run() {
    for (command, why) in [
        (r#"eval "cd tools"; sh check.sh"#, "`eval`"),
        ("eval 'cd tools'; sh check.sh", "`eval`"),
        // `trap` runs its quoted command later, like `eval`.
        ("cd tools/sub; trap 'cd ..' EXIT; sh check.sh", "a `trap`"),
        ("$'cd tools'; sh check.sh", "a `$'…'` or `$\"…\"` quote"),
    ] {
        always_runs_because(&fixture("", "", &quoted_step(command)), why);
    }
}

/// A here-doc's body is data: the lines after it are read, so a move there is followed, and
/// editing the script it reaches reruns the job. A body that moves always runs.
#[test]
fn a_here_doc_is_data_and_never_hides_a_move() {
    for command in [
        "cat <<'EOF' > notes.txt\ndon't skip this\nEOF\nsh tools/check.sh",
        "cat <<'EOF' > notes.txt\ndon't skip this\nEOF\ncd tools; sh check.sh",
    ] {
        let repo = fixture("", "", &block_step(command));
        assert_eq!(always_runs_warning(&repo), None, "{command}");
        editing_the_script_reruns(&repo);
    }
    always_runs_because(
        &fixture(
            "",
            "",
            &block_step("bash <<EOF\ncd tools\nEOF\nsh check.sh"),
        ),
        "a here-doc holding a change of directory",
    );
}

#[test]
fn a_quote_that_never_closes_always_runs() {
    for command in [
        "echo don't stop\ncd tools; sh check.sh",
        "echo \"don't\ncd tools; sh check.sh",
    ] {
        always_runs_because(
            &fixture("", "", &block_step(command)),
            "a quote that never closes",
        );
    }
}

/// A function is read where it's defined, and only with a `{ }` body in which nothing moves:
/// anything else always runs. One that doesn't move keeps the job skipping, beside a `cd` too.
#[test]
fn a_function_beside_a_move_always_runs() {
    for (command, why) in [
        (
            "cd tools/sub; f() if true; then cd ..; fi; f; f; sh check.sh",
            "a function whose body isn't a `{ }` group",
        ),
        (
            "cd tools/sub; f() ( cd .. ); f; sh check.sh",
            "a function whose body isn't a `{ }` group",
        ),
        (
            "cd tools/sub; f() { cd ..; }; f; sh check.sh",
            "a change of directory or `set` inside",
        ),
        (
            "function f { cd tools; }; f; sh check.sh",
            "a function written with `function`",
        ),
        (
            "cd() { :; }; cd tools; sh check.sh",
            "a function cigen can't read",
        ),
    ] {
        always_runs_because(&fixture("", "", &quoted_step(command)), why);
    }
    for command in [
        "install() { echo installing; }; install; sh tools/check.sh",
        "cd tools; install() { echo installing; }; install; sh check.sh",
    ] {
        let repo = fixture("", "", &quoted_step(command));
        assert_eq!(always_runs_warning(&repo), None, "{command}");
        editing_the_script_reruns(&repo);
    }
}

/// Each `cd` that may not run doubles the places the script may be in: past 16, cigen stops.
#[test]
fn more_than_16_places_always_runs() {
    let within = "test -d a && cd a; test -d b && cd b; test -d c && cd c; test -d d && cd d; \
                  sh tools/check.sh";
    assert_eq!(
        always_runs_warning(&fixture("", "", &quoted_step(within))),
        None
    );
    let past = format!("test -d e && cd e; {within}");
    let warning = always_runs_warning(&fixture("", "", &quoted_step(&past))).expect("a warning");
    assert!(
        warning.contains("more than 16 places the script may be in"),
        "{warning}"
    );
}

/// A warning shows the line cigen stopped at, on one line, cut short.
#[test]
fn a_long_line_is_cut_short() {
    let command =
        "bash -c 'cd tools && sh check.sh && echo a long tail that goes on and on and on'";
    let warning = always_runs_warning(&fixture("", "", &quoted_step(command))).expect("a warning");
    assert!(
        warning.contains("(`bash -c 'cd tools && sh check.sh"),
        "{warning}"
    );
    assert!(warning.contains("…`"), "{warning}");
    always_runs(
        &fixture("", "", &quoted_step("eval x; cd tools")),
        "eval x; cd tools",
    );
}
