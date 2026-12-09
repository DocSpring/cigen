//! #532: GitHub's old workflow commands change later steps' `PATH` and environment where a
//! runner allows them (`ACTIONS_ALLOW_UNSECURE_COMMANDS`). The runner reads their names in any
//! letter case, and the real `::set-env` takes a `name=` parameter, so each spelling makes the
//! job always run; and so does turning them on in an `env:` or through `$GITHUB_ENV`, since any
//! step may then print one cigen can't see.

mod support;

use support::working_directory::{always_runs_warning, fixture, step};

fn warning(extra: &str, steps: &[&str]) -> Option<String> {
    let steps: String = steps.iter().map(|command| step(command)).collect();
    always_runs_warning(&fixture("", extra, &steps))
}

const ON: &str = "        env:\n          ACTIONS_ALLOW_UNSECURE_COMMANDS: \"true\"\n";

#[test]
fn each_spelling_of_a_workflow_command_makes_the_job_run() {
    for command in [
        "echo \"::set-env name=PATH::$PWD/bin:$PATH\"",
        "echo \"::SET-ENV name=PATH::bin\"",
        "echo \"::ADD-PATH::$PWD/bin\"",
        "echo \"::Add-Path::bin\"",
    ] {
        assert!(
            warning("", &[command, "make"]).is_some(),
            "{command}: no warning"
        );
    }
}

#[test]
fn turning_workflow_commands_on_makes_the_job_run() {
    let built = "printf '::%s name=PATH::bin\\n' set-env";
    let said = warning(ON, &[built, "make"]).expect("no warning");
    assert!(said.contains("ACTIONS_ALLOW_UNSECURE_COMMANDS"), "{said}");
    let through = "echo ACTIONS_ALLOW_UNSECURE_COMMANDS=true >> \"$GITHUB_ENV\"";
    assert!(warning("", &[through, "make"]).is_some());
    // Left off, or set to false, the printf prints text and the job can skip.
    let off = "        env:\n          ACTIONS_ALLOW_UNSECURE_COMMANDS: \"false\"\n";
    assert_eq!(warning(off, &[built, "make"]), None);
    assert_eq!(warning("", &[built, "make"]), None);
}
