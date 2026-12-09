//! #551: a write target with `..` is placed from the directories the step may be in (its
//! `working-directory` and any `cd`), and a symbolic link's text from where the link lives.
//! Before, `cp a ../build/app` from `server/` read as a write outside the project, and so did
//! `ln -s ../build/models data/models`, so the job always ran. Each step still leaves the job
//! running when what it names changes.

mod support;

use support::working_directory::{always_runs_warning, editing_the_script_reruns, fixture, step};

fn in_dir(dir: &str, command: &str) -> String {
    format!(
        "          - name: Run tests\n            run: {command}\n            working-directory: {dir}\n"
    )
}

const OUTSIDE: &str = "a write outside the project";

#[test]
fn a_climbing_write_that_stays_in_the_project_skips_and_reruns_on_an_edit() {
    for step in [
        in_dir("tools/sub", "cp ../check.sh ../../src/app"),
        in_dir("tools", "cp check.sh ../src/app"),
        in_dir("tools", "cp -t .. check.sh"),
        step("'cd tools/sub && cp ../check.sh ../../src/t'"),
        in_dir("tools", "cat check.sh > ../out.log"),
        // A piped command runs where the pipeline's first one does.
        in_dir("tools", "cat check.sh | tee ../out.log"),
    ] {
        let repo = fixture("", "", &step);
        assert_eq!(always_runs_warning(&repo), None, "{step}");
        editing_the_script_reruns(&repo);
    }
}

#[test]
fn a_climbing_write_that_leaves_the_project_always_runs() {
    for step in [
        in_dir("tools", "cp check.sh ../../x"),
        step("'cp tools/check.sh ../x'"),
        step("'cd tools && cp check.sh ../../x'"),
        in_dir("tools", "cat check.sh > ../../out.log"),
        // From `tools` or `tools/sub`: one of them leaves.
        step("'cd tools/sub || cd tools; cp ../check.sh ../../x'"),
        // A function runs where it's called, from anywhere: a climb in one is never placed.
        in_dir("tools", "f() { echo x > ../src/y.log; }"),
    ] {
        let warning = always_runs_warning(&fixture("", "", &step)).expect(&step);
        assert!(warning.contains(OUTSIDE), "{step}: {warning}");
    }
}

#[test]
fn a_link_text_is_read_where_the_link_lives() {
    for step in [
        step("'ln -s ../build/models tools/models && cat tools/check.sh'"),
        step("'cd tools && ln -s ../build/models models && cat check.sh'"),
        step("'ln -sf -t tools ../build/models && cat tools/check.sh'"),
        // Dangling, in the project: `tools/build/models`.
        step("'ln -s build/models tools/models && cat tools/check.sh'"),
    ] {
        let repo = fixture("", "", &step);
        assert_eq!(always_runs_warning(&repo), None, "{step}");
        editing_the_script_reruns(&repo);
    }
    for step in [
        step("'ln -s ../../x tools/models'"),
        step("'ln -s ../x models'"),
        step("'cd tools && ln -s ../../x models'"),
        // `-r` reads the text from the step's directory, as a path.
        step("'ln -sr ../x tools/models'"),
    ] {
        let warning = always_runs_warning(&fixture("", "", &step)).expect(&step);
        assert!(warning.contains(OUTSIDE), "{step}: {warning}");
    }
}
