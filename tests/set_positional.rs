//! #553: `set -- <words>` sets the positional parameters and runs nothing, so a step with one
//! skips like any other, and still reruns when the script it runs changes. Before, it was
//! refused as "a `set` option cigen doesn't read" and the job always ran.

mod support;

use support::working_directory::{
    always_runs_warning, block_step, editing_the_script_reruns, fixture,
};

#[test]
fn a_step_that_sets_positional_parameters_skips_and_reruns_on_an_edit() {
    for command in [
        "set -- tools/*.sh\necho \"first: $1, $# in all\"\nsh tools/check.sh",
        "set -e -- -x\nsh tools/check.sh",
    ] {
        let repo = fixture("", "", &block_step(command));
        assert_eq!(always_runs_warning(&repo), None, "{command}");
        editing_the_script_reruns(&repo);
    }
}

/// What a parameter holds is a value cigen can't see: one that may name a script is refused for
/// that, not for `set`.
#[test]
fn a_parameter_that_may_name_a_script_is_refused_for_itself() {
    let command = "set -- tools/*.sh\nsh \"$1\"";
    let warning = always_runs_warning(&fixture("", "", &block_step(command))).expect(command);
    assert!(!warning.contains("`set`"), "{warning}");
    assert!(warning.contains("$1"), "{warning}");
}
