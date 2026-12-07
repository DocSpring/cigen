//! The shallow checkout command (`circleci: { checkout: { shallow: true } }`) checks out the
//! pipeline's commit, `$CIRCLE_SHA1`, or fails. Falling back to the branch's tip would let a job
//! (a recorder included) hash, test and record a pass for a newer commit than the pipeline's.

use crate::support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  checkout:\n    shallow: true\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: cimg/base:current\ninputs: \"src/**/*\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    repo
}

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

#[test]
fn a_shallow_checkout_checks_out_the_pipelines_commit() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let report = sim.run_circleci(&push(&sha)).expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    let checkout = &report.job("test").steps[0];
    assert!(
        checkout.log.contains(&format!("Checked out to: {sha}")),
        "{report}"
    );
}

#[test]
fn a_commit_the_remote_doesnt_have_fails_instead_of_checking_out_the_branch() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    // As when the pipeline's commit was force-pushed away: the branch has another tip.
    let missing = "0123456789abcdef0123456789abcdef01234567";
    sim.runner_env("CIRCLE_SHA1", missing);
    let report = sim.run_circleci(&push(&sha)).expect("run the pipeline");
    let setup = report.job("setup");
    assert_eq!(setup.result, Outcome::Failure, "{report}");
    let checkout = &setup.steps[0];
    assert!(
        checkout.log.contains(missing) && !checkout.log.contains("Checked out to:"),
        "{report}"
    );
}

#[test]
fn a_tag_moved_since_the_pipeline_started_fails() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let tagged = repo.commit("initial");
    repo.write("README.md", "# later\n");
    let later = repo.commit("a later commit");
    // The pipeline ran for v1 at `tagged`; by the time a job checks out, v1 points at `later`.
    repo.git_output(&["tag", "-f", "v1", &later]);
    sim.runner_env("CIRCLE_TAG", "v1");
    let report = sim.run_circleci(&push(&tagged)).expect("run the pipeline");
    let setup = report.job("setup");
    assert_eq!(setup.result, Outcome::Failure, "{report}");
    let checkout = &setup.steps[0];
    assert!(
        checkout.log.contains("The tag v1 has moved") && checkout.log.contains(&tagged),
        "{report}"
    );
    assert!(!checkout.log.contains("Checked out to:"), "{report}");
}
