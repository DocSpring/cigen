//! Steps cigen adds to a job of its own: the wait before recording a pass, a planned job's
//! passed marker, and the `shell:` every run step it writes carries.

use crate::hash_step::{JOB_HASH_ENV, toolchains_checked};
use crate::planner::{PASSED, UNCHECKED};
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
/// A `checked` job (one with modules, or whose plan handed it action refs) also needs the Rust
/// toolchains it installed to be the ones its hash covered, and the action refs to have pointed
/// to the plan's commits when its hash step asked again (`cigen check-toolchains`); when they
/// don't, the gate records nothing for it and it runs again next time, and the job keeps its
/// result. In a GitHub matrix, the entry whose check fails also sets `cigen_unchecked=true`
/// (`UNCHECKED`): the other entries' `cigen_passed` would otherwise stand for it.
pub(super) fn passed_step(checked: bool, matrix: bool) -> Mapping {
    let mark = format!("echo \"{PASSED}=true\" >> \"$GITHUB_OUTPUT\"\n");
    let script = if checked && matrix {
        format!(
            "if {}; then\n  {mark}else\n  echo \"{UNCHECKED}=true\" >> \"$GITHUB_OUTPUT\"\nfi\n",
            toolchains_checked()
        )
    } else if checked {
        format!("if {}; then\n  {mark}fi\n", toolchains_checked())
    } else {
        mark
    };
    let mut step = Mapping::new();
    step.insert("name".into(), "Mark the job passed".into());
    step.insert("id".into(), PASSED.into());
    step.insert("if".into(), "${{ success() }}".into());
    step.insert("run".into(), Value::String(script));
    if checked {
        let mut env = Mapping::new();
        env.insert("JOB_HASH".into(), JOB_HASH_ENV.into());
        step.insert("env".into(), Value::Mapping(env));
    }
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
