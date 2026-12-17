//! A job's `label_env:` (#795): the `env:` variables whose values only label its output. A
//! `<< pipeline.id >>` there, which differs in every pipeline, still lets the job skip on its
//! pass. Any other pipeline value in the job counts as before: the same `<< pipeline.id >>` in a
//! step, or an `env:` variable the list leaves out, keeps the job running.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

/// Runs the pipeline twice on one commit, so the second has a new `pipeline.id`, and returns
/// whether `test` ran the second time.
fn reran(definition: &str) -> (bool, PipelineReport) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/test.yml", definition)
        .write("src/run.sh", "echo tests pass\n")
        .generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &sha);
    assert_eq!(first.job("test").result, Outcome::Success, "{first}");
    let second = run(&mut sim, &sha);
    (second.ran("test"), second)
}

const LABELLED: &str = "image: cimg/base:current\ninputs: [\"src/**/*\"]\nenv:\n  RESULTS_NONCE: << pipeline.id >>\nlabel_env:\n  RESULTS_NONCE: the results service's build nonce; the tests never read it\nsteps:\n  - run: sh src/run.sh\n";

#[test]
fn a_labelled_pipeline_id_lets_the_job_skip() {
    let (ran, report) = reran(LABELLED);
    assert!(
        !ran,
        "a new pipeline.id in a labelled variable reran the job: {report}"
    );
}

#[test]
fn the_labelled_value_still_reaches_the_job() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &LABELLED.replace(
                "sh src/run.sh",
                "test -n \"$RESULTS_NONCE\" && sh src/run.sh",
            ),
        )
        .write("src/run.sh", "echo tests pass\n")
        .generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &sha);
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");
}

#[test]
fn an_unlisted_pipeline_value_in_the_same_job_keeps_it_running() {
    let in_a_step = LABELLED.replace(
        "  - run: sh src/run.sh\n",
        "  - run: echo build << pipeline.id >>\n  - run: sh src/run.sh\n",
    );
    let (ran, report) = reran(&in_a_step);
    assert!(
        ran,
        "the same pipeline.id in a step was dropped from the job: {report}"
    );

    // `replacen`: `label_env:` ends in `env:` too, and must not list `PIPELINE`.
    let unlisted_variable =
        LABELLED.replacen("\nenv:\n", "\nenv:\n  PIPELINE: << pipeline.id >>\n", 1);
    assert!(!unlisted_variable.contains("label_env:\n  PIPELINE"));
    let (ran, report) = reran(&unlisted_variable);
    assert!(
        ran,
        "an unlisted variable's pipeline.id was dropped from the job: {report}"
    );
}
