//! A `!` that's an argument (`test ! -f x`) is read like any other word: the job still skips,
//! and the script the step names is still followed. Before, the grammar took every `!` for
//! negation, refused it, and the job always ran.

mod support;

use support::working_directory::{
    always_runs_because, block_step, editing_the_script_reruns, fixture, fixture_in, step,
};

#[test]
fn a_bang_argument_lets_the_job_skip_and_the_script_is_still_followed() {
    for command in [
        "test ! -f x && sh ./tools/check.sh",
        "[ ! -d x ] && sh tools/check.sh",
        "if [ ! -d x ]; then sh tools/check.sh; fi",
    ] {
        editing_the_script_reruns(&fixture("", "", &step(&format!("'{command}'"))));
    }
}

/// A `!` after `time` and its options negates the command after it, so a command the grammar
/// refuses (`trap`, `alias`) is still refused there, and the job always runs. Before, the `!`
/// was read as the command word: the DEBUG trap and the alias sourced `tools/go.sh`, which
/// moves into `tools/sub`, and editing `tools/sub/check.sh` left the job skipping.
#[test]
fn a_bang_after_time_hides_no_command() {
    for (script, why) in [
        (
            "time -p ! trap \". tools/go.sh\" DEBUG\nsh check.sh",
            "a `trap`",
        ),
        (
            "time -p ! shopt -s expand_aliases\ntime -p ! alias src=.\nsrc tools/go.sh\nsh check.sh",
            "`shopt`",
        ),
    ] {
        let repo = fixture_in("", "", "", &block_step(script), "tools/sub/check.sh");
        repo.write("tools/go.sh", "cd tools/sub\n");
        always_runs_because(&repo, why);
    }
}
