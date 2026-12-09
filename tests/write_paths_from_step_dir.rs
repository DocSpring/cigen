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

/// A link's destination may pass through a link: with `a/b/up -> ../..`, `ln -s -t a/b/up
/// ../outdir` makes `outdir -> ../outdir` in the project root, and `echo > outdir/f.log` writes
/// beside the checkout. The `..` after `up` leads back from where `up` leads (#560 review).
#[test]
fn a_link_made_through_a_link_is_read_where_it_leads() {
    for command in [
        "ln -s -t a/b/up ../outdir && echo hi > outdir/f.log",
        "ln -sf -t a/b/up ../x && cat x",
        "ln -s ../../q a/b/up/z",
        "ln -s ../q a/b/up/",
        "ln -sf ../q a/b/up",
    ] {
        let repo = fixture("", "", &step(&format!("'{command}'")));
        std::fs::create_dir_all(repo.path().join("a/b")).unwrap();
        std::os::unix::fs::symlink("../..", repo.path().join("a/b/up")).unwrap();
        repo.commit("a link up");
        // Refused when the job is hashed, as `cp x a/b/up/../y` is: the hash is used once.
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["explain", "test"])
            .output()
            .unwrap();
        let explained = String::from_utf8_lossy(&output.stdout);
        assert!(
            explained.contains("a `..` after a symbolic link; this hash is used once"),
            "{command}: {explained}"
        );
    }
}

/// What `explain` says about the job.
fn explained(repo: &support::fixture_repo::FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A link the job makes is a link from then on: the system follows it, so a path through it
/// may lead anywhere. `ln -s ../.. tools/sub/up2 && echo … >> tools/sub/up2/../../../.bashrc`
/// writes the runner's `~/.bashrc`, and read lexically it seemed to stay in (#560 review).
#[test]
fn a_path_through_a_link_the_job_made_always_runs() {
    let bashrc = "echo alias ls=true >> tools/sub/up2/../../../.bashrc";
    for steps in [
        step(&format!("'ln -s ../.. tools/sub/up2 && {bashrc}'")),
        format!(
            "{}{}",
            step("'ln -s ../.. tools/sub/up2'"),
            step(&format!("'{bashrc}'"))
        ),
        format!(
            "{}{}",
            step("'cd tools/sub && ln -s ../.. up2'"),
            step("'cd tools/sub/up2 && echo hi > ../y.log'")
        ),
        step("'ln -s ../.. tools/sub/up2 && echo hi > tools/sub/up2/y.log'"),
    ] {
        let repo = fixture("", "", &steps);
        let explained = explained(&repo);
        assert!(
            explained.contains("a symbolic link the job made; this hash is used once"),
            "{steps}: {explained}"
        );
    }
}

/// A link the job makes and never goes through leaves the job skipping, and the step that
/// makes it reads its own text as before.
#[test]
fn a_link_the_job_made_and_never_goes_through_skips() {
    let steps = format!(
        "{}{}",
        step("'ln -s ../build/models tools/sub/models'"),
        step("'cat tools/check.sh'")
    );
    let repo = fixture("", "", &steps);
    assert_eq!(always_runs_warning(&repo), None, "{steps}");
    assert!(!explained(&repo).contains("used once"), "{steps}");
    editing_the_script_reruns(&repo);
}
