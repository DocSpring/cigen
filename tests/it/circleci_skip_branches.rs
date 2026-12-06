//! Which branch's passes a CircleCI pipeline may reuse. CircleCI's cache is shared by every
//! branch, so the pass key names the branch: a pipeline reuses passes from its own branch and
//! from `main`, as GitHub's cache scopes allow, and never another branch's. A job can behave
//! differently on another branch (`$CIRCLE_BRANCH`, `<< pipeline.git.branch >>`, a context only
//! `main` may use), so a pass there says nothing about this one.

use crate::support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// `test` fails on `main` and passes everywhere else.
const TEST: &str = "image: cimg/base:current\ninputs: [\"tests/**/*\"]\nsteps:\n  - run:\n      name: Run tests\n      command: sh tests/test.sh\n";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/test.yml", TEST)
        .write(
            "tests/test.sh",
            "if [ \"$CIRCLE_BRANCH\" = main ]; then echo 'fails on main'; exit 1; fi\n",
        )
        .generate();
    repo
}

fn simulator() -> (FixtureRepo, Simulator, String) {
    let repo = fixture();
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    (repo, sim, sha)
}

fn run(sim: &mut Simulator, branch: &str, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

#[test]
fn a_pass_on_a_feature_branch_is_never_reused_on_main() {
    let (_repo, mut sim, sha) = simulator();
    let report = run(&mut sim, "feature", &sha);
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");

    let report = run(&mut sim, "main", &sha);
    assert!(report.ran("test"), "main reused feature's pass: {report}");
    assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}

#[test]
fn a_feature_branch_reuses_its_own_passes_and_mains() {
    let (repo, mut sim, sha) = simulator();
    let report = run(&mut sim, "feature", &sha);
    assert!(report.ran("test"), "{report}");
    let report = run(&mut sim, "feature", &sha);
    assert!(!report.ran("test"), "feature's own pass: {report}");

    // A pass on `main`, with a test that passes there, is reused on any branch.
    repo.write("tests/test.sh", "echo passing\n");
    let fixed = repo.commit("pass on main too");
    let report = run(&mut sim, "main", &fixed);
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");
    let report = run(&mut sim, "other", &fixed);
    assert!(!report.ran("test"), "main's pass: {report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
}
