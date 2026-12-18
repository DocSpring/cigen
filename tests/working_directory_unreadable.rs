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
        "setup() { echo installing; }; setup; sh tools/check.sh",
        "cd tools; setup() { echo installing; }; setup; sh check.sh",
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
    let repo = fixture("", "", &quoted_step(within));
    // The script in each of the 16 places.
    for places in 1..16_u32 {
        let dirs: String = (["a/", "b/", "c/", "d/"].iter().enumerate())
            .filter(|(bit, _)| places & (1 << bit) != 0)
            .map(|(_, dir)| *dir)
            .collect();
        repo.write(&format!("{dirs}tools/check.sh"), "echo checking\n");
    }
    assert_eq!(always_runs_warning(&repo), None);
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
