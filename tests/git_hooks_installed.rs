//! #533: a command that may install git hooks (`pre-commit install`, `npx husky`, `npm ci`
//! running husky's `prepare`) writes `.git/hooks/*` or sets `core.hooksPath`, and a later git
//! command that runs hooks (`git commit`) runs them without naming them. The job always runs,
//! whether the two are in one step or two (within one, as a command after a write).

mod support;

use support::working_directory::{always_runs_warning, fixture, step};

const WHY: &str = "a git command that runs hooks after a command that may install them";

fn warning(steps: &[&str]) -> Option<String> {
    let steps: String = steps.iter().map(|command| step(command)).collect();
    always_runs_warning(&fixture("", "", &steps))
}

#[test]
fn installing_hooks_then_committing_makes_the_job_run() {
    for install in [
        "pre-commit install",
        "npx husky",
        "npx husky install tools/hooks",
        "pnpm exec husky",
        "npm ci",
        "yarn",
        "pnpm install --frozen-lockfile",
        "npx lefthook install",
        "npx simple-git-hooks",
    ] {
        for then in [
            "git commit -m release",
            "git -c user.name=ci push origin main",
        ] {
            let said = warning(&[install, then]).unwrap_or_else(|| panic!("{install}: no warning"));
            assert!(said.contains(WHY), "{install} then {then}: {said}");
            // Within one step a command after any of them was refused already.
            let one = format!("{install} && {then}");
            assert!(warning(&[&one]).is_some(), "{one}: no warning");
        }
    }
}

#[test]
fn hooks_that_run_nothing_or_installs_that_run_no_scripts_leave_the_job_skipping() {
    for steps in [
        ["npm ci --ignore-scripts", "git commit -m release"],
        ["pre-commit run --all-files", "git commit -m release"],
        ["npm ci", "git log -1"],
        ["npm test", "git commit -m release"],
    ] {
        assert_eq!(warning(&steps), None, "{steps:?}");
    }
}
