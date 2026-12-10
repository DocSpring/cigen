//! The twelfth review of #126, each case proven in mockci. A step that puts a project directory
//! on `PATH`, hands a script to `sort`, `find`, `xargs` or a function named like a trusted
//! command, evaluates arithmetic on a value cigen can't see, writes a script and runs it, or
//! builds a path in text a shell runs with `-c` always runs, and runs again after an edit to the
//! script. Common steps the eleventh review refused (`tee` to the step summary, `cargo build
//! --target "$TARGET"`, `git ls-files | xargs rustfmt`) let the job skip again.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};
use support::working_directory::{always_runs_because, block_step, editing_reruns, fixture, step};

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
fn a_project_directory_on_path_always_runs() {
    for command in [
        "PATH=\"$PWD/tools:$PATH\" sh tools/check.sh",
        "PATH=tools:$PATH; sh tools/check.sh",
        "printf -v PATH %s \"$PWD/tools:$PATH\"; sh tools/check.sh",
    ] {
        always_runs_and_follows_edits(&fixture("", "", &step(command)), "a change to `PATH`");
    }
    // Across steps, through `$GITHUB_PATH`.
    let steps = "          - run: echo \"$GITHUB_WORKSPACE/tools\" >> \"$GITHUB_PATH\"\n          \
                 - name: Run tests\n            run: sh tools/check.sh\n";
    always_runs_and_follows_edits(&fixture("", "", steps), "`$GITHUB_PATH`");
}

#[test]
fn a_script_handed_to_a_runner_always_runs() {
    for (command, why) in [
        (
            "printf 'sh tools/check.sh\\n' | sort -S 1K --compress-program=sh",
            "a `sort` option that runs a program",
        ),
        (
            "cat() { xargs sh; }; echo tools/check.sh | cat",
            "a function named like a command cigen trusts",
        ),
        (
            "S='x[$(sh tools/check.sh >&2)]'; [[ $S -eq 0 ]] || true",
            "arithmetic on a value cigen can't see",
        ),
        (
            "find tools -name check.sh -exec sh '{}' ';'",
            "`find` running",
        ),
        ("printf tools/check.sh | xargs sh", "`xargs` running"),
        (
            "echo 'sh tools/check.sh' > gen.sh; sh gen.sh",
            "a write to a file a program may read",
        ),
        ("sh -c \"sh tools/check''.sh\"", "text a shell runs"),
        // An allow-listed program's excluded forms.
        (
            "T=check; cargo run --bin \"$T\" || sh tools/$T.sh",
            "a value cigen can't see",
        ),
    ] {
        always_runs_and_follows_edits(&fixture("", "", &step(command)), why);
    }
}

#[test]
fn common_steps_with_values_cigen_cant_see_still_skip() {
    let repo = fixture(
        "",
        "",
        &block_step(
            "PATH=\"$HOME/.cargo/bin:$PATH\"\n\
             sh tools/check.sh | tee -a \"$GITHUB_WORKSPACE/summary.log\"\n\
             T=x\n\
             cargo build --target \"$T\" 2>/dev/null || true\n\
             rustup target add \"$T\" 2>/dev/null || true\n\
             go test ./... -run \"$T\" 2>/dev/null || true\n\
             curl -fsS -H \"X-T: $T\" -o /dev/null file:///dev/null || true\n\
             git ls-files \"$T\"\n\
             git ls-files -z '*.rs' | xargs -0 -r rustfmt --check 2>/dev/null || true",
        ),
    );
    editing_reruns(&repo, "tools/check.sh");
    // A runner directory added to `PATH` for later steps.
    let steps = "          - run: echo \"$HOME/.local/bin\" >> \"$GITHUB_PATH\"\n          \
                 - name: Run tests\n            run: sh tools/check.sh\n";
    editing_reruns(&fixture("", "", steps), "tools/check.sh");
}
