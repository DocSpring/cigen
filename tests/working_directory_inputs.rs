//! A script a step runs from its working directory is an input of the job, wherever the
//! directory is set: the step's `working-directory`, GitHub's `defaults.run.working-directory`
//! (job, workflow or top level), a `cd` earlier in the script, or a CircleCI run step's
//! `working_directory`. Missing one is a false skip: editing the script left the job skipping.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A GitHub job that declares `src/**` and runs `tools/check.sh` through `step` (its config,
/// indented under `steps:`), with `extra` added to the job's config. `top` goes at the top of
/// the config.
fn fixture(top: &str, extra: &str, step: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n{extra}        steps:\n{step}"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("tools/sub/README.md", "a directory below tools\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

/// Runs the job, runs it again (it skips), edits the script, and asserts the job runs.
fn editing_the_script_reruns(repo: &FixtureRepo) {
    let mut sim = simulator(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("tools/check.sh", "echo checking harder\n");
    let changed = repo.commit("change the script");
    assert!(
        tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()),
        "editing tools/check.sh left the job skipping"
    );
}

#[test]
fn a_steps_working_directory() {
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - name: Run tests\n            run: sh ./check.sh\n            \
         working-directory: tools\n",
    ));
}

#[test]
fn a_working_directory_below_the_script_with_dot_dot() {
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - name: Run tests\n            run: sh ../check.sh\n            \
         working-directory: tools/sub\n",
    ));
}

#[test]
fn a_cd_earlier_in_the_script() {
    editing_the_script_reruns(&fixture(
        "",
        "",
        "          - run: { name: Run tests, command: cd tools && sh check.sh }\n",
    ));
}

#[test]
fn the_jobs_default_working_directory() {
    editing_the_script_reruns(&fixture(
        "",
        "        github:\n          defaults:\n            run:\n              \
         working-directory: tools\n",
        "          - run: { name: Run tests, command: sh check.sh }\n",
    ));
}

#[test]
fn the_top_level_default_working_directory() {
    editing_the_script_reruns(&fixture(
        "github:\n  defaults:\n    run:\n      working-directory: tools\n",
        "",
        "          - run: { name: Run tests, command: sh check.sh }\n",
    ));
}

/// `cigen hash --job test` in a repository holding `files`.
fn job_hash(files: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A CircleCI job checks the repository out into its own `working_directory`, so only a run
/// step's `working_directory` moves where its paths start.
#[test]
fn a_circleci_run_steps_working_directory() {
    let config = "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                  image: cimg/base:current\n        inputs: ['src/**']\n        \
                  circleci:\n          working_directory: ~/repo\n        steps:\n          \
                  - run:\n              name: Run tests\n              command: sh check.sh\n              \
                  working_directory: tools\n";
    let hash = |script: &str| {
        job_hash(&[
            ("cigen.yml", config),
            ("tools/check.sh", script),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    assert_ne!(hash("echo checking\n"), hash("echo checking harder\n"));
}

/// A file in the working directory that no word names stays out of the hash.
#[test]
fn a_file_no_step_names_still_skips() {
    let hash = |text: &str| {
        job_hash(&[
            (
                "cigen.yml",
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                 image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
                 - name: Run tests\n            run: sh ./check.sh\n            \
                 working-directory: tools\n",
            ),
            ("tools/check.sh", "echo checking\n"),
            ("tools/other.sh", text),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    assert_eq!(hash("echo one\n"), hash("echo two\n"));
}
