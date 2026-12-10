//! The thirteenth round of #126, each case proven in mockci: what round 12's allow-list, `xargs`
//! form and `tee` let through, a runner behind a wrapper, a shell's options before its `-c` text,
//! an integer variable and `dd of=`. Each job always runs, and runs again after an edit to the
//! script.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};
use support::working_directory::{always_runs_because, editing_reruns, fixture, step};

/// The job is refused, or always runs, its error or warning holds `why`, and an edit to the
/// script runs it again.
fn always_runs_and_follows_edits(repo: &FixtureRepo, why: &str) {
    always_runs_because(repo, why);
    // Refused under `strict_inputs`, it has no workflow to run: generate failed, naming `why`.
    if !repo.path().join(WORKFLOW).exists() {
        return;
    }
    repo.write("tools/check.sh", "echo checking harder\n");
    let changed = repo.commit("change the script");
    let run = simulator(repo).run(WORKFLOW, &push(&changed)).unwrap();
    assert!(run.job("test").ran("Run tests"), "{run}");
}

#[test]
fn what_round_twelve_let_through_always_runs() {
    for (command, why) in [
        (
            "F=--config; cargo build $F x 2>/dev/null || sh tools/check.sh",
            "a value cigen can't see",
        ),
        (
            "echo tools/check.sh | xargs -tI rustfmt sh rustfmt",
            "`xargs` running",
        ),
        (
            "xargs() { sh; }; echo 'sh tools/check.sh' | xargs rustfmt",
            "a function named like a command cigen trusts",
        ),
        (
            "T=gen.sh; echo 'sh tools/check.sh' | tee $T; sh gen.sh",
            "a `tee` target cigen can't see",
        ),
        (
            "env find tools -name check.sh -exec sh '{}' ';'",
            "`find` running",
        ),
        ("sh -c -- \"sh tools/check''.sh\"", "text a shell runs"),
        (
            "S=1; declare -i n; n=$S; sh tools/check.sh",
            "an integer variable",
        ),
        (
            "echo 'sh tools/check.sh' > a; dd if=a of=gen.sh 2>/dev/null; sh gen.sh",
            "a write to a file a program may read",
        ),
    ] {
        always_runs_and_follows_edits(&fixture("", "", &step(command)), why);
    }
}

#[test]
fn quoted_values_of_harmless_options_still_skip() {
    let repo = fixture(
        "",
        "",
        &step(
            "sh tools/check.sh; T=x; cargo build --target \"$T\" 2>/dev/null || true; \
             git ls-files -z | xargs -0 -r -n 1 rustfmt --check 2>/dev/null || true",
        ),
    );
    editing_reruns(&repo, "tools/check.sh");
}
