//! A `!` that's an argument (`test ! -f x`) is read like any other word: the job still skips,
//! and the script the step names is still followed. Before, the grammar took every `!` for
//! negation, refused it, and the job always ran.

mod support;

use support::working_directory::{editing_the_script_reruns, fixture, step};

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
