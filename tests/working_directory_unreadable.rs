//! Scripts cigen can't read fully make the job always run: `eval`, a `cd` in the command word,
//! a quote that never closes, a function of any form, and more places than it follows. A
//! here-doc's body is read as data, so the script after it is still followed.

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
    for (command, word) in [
        (r#"eval "cd tools"; sh check.sh"#, "eval cd tools"),
        ("eval 'cd tools'; sh check.sh", "eval cd tools"),
        (
            r#"eval "cd tools && sh check.sh""#,
            "eval cd tools && sh check.sh",
        ),
        ("$'cd tools'; sh check.sh", "cd tools"),
        // `trap` runs its quoted command later, like `eval`.
        ("cd tools/sub; trap 'cd ..' EXIT; sh check.sh", "cd .."),
    ] {
        always_runs(&fixture("", "", &quoted_step(command)), word);
    }
}

/// An apostrophe in a here-doc doesn't swallow the script: the `cd` after it is followed.
#[test]
fn a_here_doc_is_read_as_data() {
    let command = "cat <<'EOF' > notes.txt\ndon't skip this\nEOF\ncd tools; sh check.sh";
    let repo = fixture("", "", &block_step(command));
    assert_eq!(always_runs_warning(&repo), None);
    editing_the_script_reruns(&repo);
    // One that never ends, or that may change directory, always runs.
    for (command, why) in [
        (
            "cat <<EOF > notes.txt\ndon't skip\ncd tools; sh check.sh",
            "a here-doc that never ends",
        ),
        (
            "bash <<EOF\ncd tools\nEOF\nsh check.sh",
            "a here-doc that mentions `cd`",
        ),
    ] {
        always_runs_because(&fixture("", "", &block_step(command)), why);
    }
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

/// A function's body may be any compound command, run any number of times, so no move after a
/// function's definition is followed. One with no move after it keeps the job skipping.
#[test]
fn any_function_always_runs() {
    for (command, why) in [
        (
            "cd tools/sub; f() if true; then cd ..; fi; f; f; sh check.sh",
            "`cd ..` after a function (`f()`), which may run it",
        ),
        (
            "cd tools/sub; f() { cd ..; }; f; sh check.sh",
            "`cd ..` after a function (`f()`), which may run it",
        ),
        (
            "function f { cd tools; }; f; sh check.sh",
            "`cd tools` after a function (`function f`), which may run it",
        ),
    ] {
        always_runs_because(&fixture("", "", &quoted_step(command)), why);
    }
    let repo = fixture(
        "",
        "",
        &quoted_step("cd tools; install() { echo installing; }; install; sh check.sh"),
    );
    assert_eq!(always_runs_warning(&repo), None);
    editing_the_script_reruns(&repo);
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

/// A warning shows a long or multi-line word on one line, cut short.
#[test]
fn a_long_word_is_shown_on_one_line() {
    let command =
        "bash -c 'cd tools\n  && sh check.sh\n  && echo a long tail that goes on and on and on'";
    let warning = always_runs_warning(&fixture("", "", &block_step(command))).expect("a warning");
    assert!(
        warning.contains("`cd tools && sh check.sh && echo a long tail"),
        "{warning}"
    );
    assert!(warning.contains("…`"), "{warning}");
}
