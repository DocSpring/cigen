//! The fixture for a producer's outputs (`artifacts:`, sc-9471) under the GitHub planner:
//! `build` makes `dist/` and `out/sub/` (untracked directories inside the checkout, which a
//! checkout's clean would remove) and lists them in `artifacts:`; `test` needs it and uses them.

use super::fixture_repo::FixtureRepo;
use super::planner::{green, run};
use super::skip::{push, simulator};
use cigen_mockci::{Outcome, RunReport, Simulator};

/// The prefix of every cache entry `build` saves.
pub const ENTRIES: &str = "cigen/1/0/build/";

/// The run artifact `build` hands its outputs on in.
pub const ARTIFACT: &str = "cigen-outputs-build";

/// `build` makes both outputs. `test` fails when the runner sets `FAIL_TESTS` (to fail it once).
pub const BUILD: &str = "          - run: { name: Build, command: 'mkdir -p dist out/sub && cp src/app.txt dist/ && touch out/sub/made' }\n";

pub fn fixture(build_steps: &str) -> FixtureRepo {
    fixture_with(build_steps, &[])
}

/// [`fixture`], with `files` (path, contents) written before it generates.
pub fn fixture_with(build_steps: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             build:\n        inputs: ['src/**']\n        \
             artifacts: [{{path: dist}}, {{path: out}}]\n        steps:\n{build_steps}      \
             test:\n        needs: [build]\n        inputs: ['tests/**']\n        steps:\n          \
             - run: {{ name: Run tests, command: sh tests/test.sh }}\n"
        ),
    )
    .write("src/app.txt", "version one\n")
    .write(
        "tests/test.sh",
        "echo \"dist holds $(cat dist/app.txt)\"\ntest -f out/sub/made\n[ -z \"${FAIL_TESTS:-}\" ]\n",
    )
    .generate();
    repo
}

/// `build` and `test` as they ran: whether each did its work.
pub fn ran(run: &RunReport) -> Vec<&'static str> {
    ["build", "test"]
        .into_iter()
        .filter(|job| {
            let job = run.job(job);
            match job.result {
                Outcome::Skipped => {
                    assert!(job.steps.is_empty(), "a skipped job got a runner\n{run}");
                    false
                }
                _ => true,
            }
        })
        .collect()
}

/// The fixture after a first push, which runs both and saves `build`'s entry.
pub fn started() -> (FixtureRepo, Simulator) {
    let repo = fixture(BUILD);
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    assert_eq!(ran(&first), ["build", "test"], "{first}");
    assert!(
        test_log(&first).contains("dist holds version one"),
        "{first}"
    );
    (repo, sim)
}

pub fn test_log(run: &RunReport) -> String {
    run.job("test").step("Run tests").log.clone()
}

/// The error `test` failed with, from its unpacking step: it never ran its own steps.
pub fn unpack_error(run: &RunReport) -> String {
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Failure, "{run}");
    assert!(
        !job.ran("Run tests"),
        "the tests ran without the outputs\n{run}"
    );
    unpack(job).log.clone()
}

/// `test`'s unpacking of `build`'s outputs: the `outputs-get` action's step, under the step that
/// called it.
pub fn unpack(job: &cigen_mockci::JobReport) -> &cigen_mockci::StepReport {
    job.steps
        .iter()
        .find(|step| {
            step.name == "Unpack the producer's outputs"
                && step.action.as_deref() == Some("Get build's outputs")
        })
        .unwrap_or_else(|| panic!("`{}` has no unpacking of build's outputs\n{job}", job.id))
}
