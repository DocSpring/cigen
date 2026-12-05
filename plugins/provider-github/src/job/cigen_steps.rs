//! Steps cigen adds to a job of its own: the wait before recording a pass, a planned job's
//! passed marker, and the `shell:` every run step it writes carries.

use crate::planner::PASSED;
use serde_yaml::{Mapping, Value};

/// `wait-all`, before a job records its pass: it fails if any background step failed.
pub(super) fn wait_for_background_steps() -> Mapping {
    let mut step = Mapping::new();
    step.insert(
        "name".into(),
        "Wait for background steps before recording the pass".into(),
    );
    step.insert("wait-all".into(), Value::Null);
    step
}

/// A planned job's last step: sets `cigen_passed=true` only when every step before it succeeded.
pub(super) fn passed_step() -> Mapping {
    let mut step = Mapping::new();
    step.insert("name".into(), "Mark the job passed".into());
    step.insert("id".into(), PASSED.into());
    step.insert("if".into(), "${{ success() }}".into());
    step.insert(
        "run".into(),
        Value::String(format!("echo \"{PASSED}=true\" >> \"$GITHUB_OUTPUT\"\n")),
    );
    step
}

/// `step` with `shell:` if it's a run step and there is one. GitHub runs a step without
/// `shell:` with PowerShell on Windows runners (Git Bash is `bash` there), and bash already on
/// Linux and macOS, so every step cigen writes says `shell: bash`, except in a container job.
pub(super) fn with_shell(shell: Option<&str>, mut step: Mapping) -> Mapping {
    if let Some(shell) = shell
        && step.contains_key("run")
    {
        step.insert(Value::String("shell".into()), Value::String(shell.into()));
    }
    step
}
