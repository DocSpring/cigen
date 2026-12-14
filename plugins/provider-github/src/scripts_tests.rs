//! Whether a step runs a shared script or carries its text.
use super::shared_is_smaller;

const PATH: &str = ".github/cigen/steps/sample.sh";

#[test]
fn a_step_shares_its_script_only_when_that_is_smaller() {
    let shared = super::shared_command(PATH, "");
    assert!(!shared_is_smaller("rm -f x\n", PATH, &shared));
    let long = "echo a line of the script\n".repeat(10);
    assert!(shared_is_smaller(&long, PATH, &shared));
    // Each line counts its indentation in the workflow: many short lines cost more.
    let lines = "x\n".repeat(30);
    assert!(lines.len() < shared.len() + 64 + PATH.len());
    assert!(shared_is_smaller(&lines, PATH, &shared));
}
