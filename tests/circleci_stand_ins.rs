//! `when_skipped:` on CircleCI (#573): when the setup job skips a job on its pass, the job's
//! stand-in, `cigen_skipped_<job>`, runs in its place with the job's environment, and the gate
//! checks it. A pipeline that runs the job runs no stand-in, and neither does one whose plan
//! failed or was turned off: the continued config as written has no stand-in entries.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const STAND_IN: &str = "cigen_skipped_visual";

fn fixture(stand_in_step: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/visual.yml",
            &format!(
                "image: cimg/base:current\ninputs: [\"src/**/*\"]\nenv:\n  SUITE: visual\nsteps:\n  - run: sh src/visual.sh\nwhen_skipped:\n  steps:\n    - run: {stand_in_step}\n"
            ),
        )
        .write("src/visual.sh", "echo visual tests pass\n")
        .generate();
    repo
}

/// The stand-in checks it has the job's environment.
const REPORTS: &str = "test \"$SUITE\" = visual && echo \"suite $SUITE skipped\"";

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let report = sim.run_circleci(&push(sha)).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

/// The first pipeline runs the job, records its pass, and runs no stand-in.
fn first_run(repo: &FixtureRepo, sim: &mut Simulator) -> String {
    let sha = repo.commit("initial");
    let report = run(sim, &sha);
    assert_eq!(report.job("visual").result, Outcome::Success, "{report}");
    assert!(
        !report.ran(STAND_IN),
        "the stand-in ran beside the job: {report}"
    );
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    sha
}

#[test]
fn a_skipped_job_reports_through_its_stand_in() {
    let repo = fixture(REPORTS);
    let mut sim = simulator(&repo);
    let sha = first_run(&repo, &mut sim);
    let report = run(&mut sim, &sha);
    assert!(!report.ran("visual"), "{report}");
    assert_eq!(report.job(STAND_IN).result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
}

#[test]
fn a_stand_in_that_fails_fails_the_gate() {
    let repo = fixture("exit 1");
    let mut sim = simulator(&repo);
    let sha = first_run(&repo, &mut sim);
    let report = run(&mut sim, &sha);
    assert!(!report.ran("visual"), "{report}");
    assert_eq!(report.job(STAND_IN).result, Outcome::Failure, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}

#[test]
fn skip_cache_runs_the_job_and_no_stand_in() {
    let repo = fixture(REPORTS);
    let mut sim = simulator(&repo);
    let sha = first_run(&repo, &mut sim);
    let mut parameters = serde_json::Map::new();
    parameters.insert("skip_cache".into(), serde_json::Value::Bool(true));
    let report = sim
        .run_circleci_with(&push(&sha), parameters)
        .expect("run the pipeline");
    assert_eq!(report.job("visual").result, Outcome::Success, "{report}");
    assert!(!report.ran(STAND_IN), "{report}");
}

/// A plan that fails continues with the config as written: the job runs, and its stand-in,
/// which has no entry there, doesn't. Here the plan fails because the cigen config no longer
/// loads, though the generated configs are unchanged; the job then fails its own hash step on
/// the same config, which is beside the point.
#[test]
fn a_failed_plan_runs_the_job_and_no_stand_in() {
    let repo = fixture(REPORTS);
    let mut sim = simulator(&repo);
    first_run(&repo, &mut sim);
    repo.write(".cigen/config.yml", "provider: [circleci\n");
    let sha = repo.commit("break the config");
    let report = run(&mut sim, &sha);
    // The job ran (and fails its own hash step on the broken config); its stand-in didn't.
    assert!(report.ran("visual"), "{report}");
    assert!(!report.ran(STAND_IN), "{report}");
}
