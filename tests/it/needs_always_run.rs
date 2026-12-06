//! A job whose need always runs (it has no `inputs`, so it never skips) must run too: it uses
//! what that job made, which can change on any commit (a step that installs from a branch).
//! Before the fix, the job's hash covered the need's definition only, so it skipped.

use crate::support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// `test` (inputs `src/**`) needs `floating`, which has no inputs; with `two_levels`, `test`
/// needs `middle` (inputs `lib/**`), which needs `floating`.
fn fixture(skip: &str, two_levels: bool) -> FixtureRepo {
    let (needs, middle) = if two_levels {
        (
            "middle",
            "      middle:\n        image: rust:latest\n        needs: [floating]\n        \
             inputs: ['lib/**']\n        \
             steps:\n          - run: { name: Middle, command: echo middle }\n",
        )
    } else {
        ("floating", "")
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      \
             floating:\n        image: rust:latest\n        \
             steps:\n          - run: {{ name: Install upstream, command: echo installing }}\n\
             {middle}      \
             test:\n        image: rust:latest\n        needs: [{needs}]\n        \
             inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .write("lib/x", "x\n")
    .write("README.md", "v1\n")
    .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
    .generate();
    repo
}

/// Whether `test` did its work: in-job it skips with its skip step, under the planner it gets no
/// runner at all.
fn tests_ran(run: &RunReport) -> bool {
    let job = run.job("test");
    match job.result {
        Outcome::Skipped => false,
        Outcome::Success => {
            job.steps.iter().any(|step| step.name == TEST_STEP) && job.ran(TEST_STEP)
        }
        other => panic!("test ended {other:?}\n{run}"),
    }
}

fn check(skip: &str, two_levels: bool) {
    let repo = fixture(skip, two_levels);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    // Nothing `test` reads changes, but `floating` runs again, so `test` must too.
    repo.write("README.md", "v2\n");
    let second = repo.commit("readme only");
    assert!(
        tests_ran(&sim.run(WORKFLOW, &push(&second)).unwrap()),
        "{skip}"
    );
}

#[test]
fn in_job_a_job_whose_need_always_runs_runs_too() {
    check("", false);
}

#[test]
fn under_the_planner_a_job_whose_need_always_runs_runs_too() {
    check("    skip: planner\n", false);
}

#[test]
fn a_need_two_levels_up_that_always_runs_makes_the_job_run() {
    check("", true);
    check("    skip: planner\n", true);
}
