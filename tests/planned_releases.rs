//! The planner hands each planned job the releases it resolved (`node_releases_<job>`), and the
//! job hashes them as given. For every toolchain it hands a release to, the job's hash must be the
//! plan's: a job whose hash differs records its pass under a key the plan never looks up, so it
//! never skips. Python and uv jobs did, from the python module's first release until the plan
//! stopped handing their releases on as `v3.12.8`. Each case runs the generated workflow twice in
//! mockci, against a release list on disk: the hash step must never print `cigen hash --expect`'s
//! warning, and the second run must skip the job.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push};

/// `repo` with the planner on, generated.
fn planned(repo: FixtureRepo) -> FixtureRepo {
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n",
    )
    .generate();
    repo
}

/// Every step of every job: none may say its job's hash differs from the plan's.
fn assert_hashes_match_the_plan(run: &RunReport) {
    for job in run.jobs.values() {
        for step in &job.steps {
            assert!(
                !step.log.contains("This is a cigen bug"),
                "job `{}` hashed other than its plan, so it never skips\n{run}",
                job.id
            );
        }
    }
}

/// Runs the workflow twice on one commit: the job runs, then skips on the plan's hash.
fn runs_then_skips(repo: &FixtureRepo, sim: &mut Simulator) {
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_hashes_match_the_plan(&run);
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert!(job.ran(TEST_STEP), "{run}");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_hashes_match_the_plan(&run);
    assert_eq!(
        run.job("test").result,
        Outcome::Skipped,
        "the plan must find the job's pass\n{run}"
    );
}

#[test]
fn python_and_uv() {
    let repo = planned(support::python::files(
        ": { install: false, package_manager: uv }",
    ));
    let mut sim = support::python::github_simulator(&repo);
    support::python::fakes(&mut sim);
    let _indexes = support::python::indexes(&mut sim);
    runs_then_skips(&repo, &mut sim);
}

#[test]
fn pypy() {
    let repo = planned(support::python::files(
        ": { version: pypy3.11, install: false }",
    ));
    let mut sim = support::python::github_simulator(&repo);
    let _indexes = support::python::indexes(&mut sim);
    let pypy = tempfile::tempdir().unwrap();
    support::python::publish_pypy(pypy.path(), &[("7.3.19", "3.11.11")]);
    sim.runner_env(
        "CIGEN_PYPY_VERSIONS_URL",
        &format!("file://{}", pypy.path().display()),
    );
    runs_then_skips(&repo, &mut sim);
}

#[test]
fn node() {
    let repo = planned(support::node_floating::files("github", "ubuntu-latest"));
    let mut sim = support::node_floating::github_simulator(&repo);
    let dist = tempfile::tempdir().unwrap();
    support::node_floating::publish(dist.path(), &["v22.12.0", "v22.11.0"]);
    support::node_floating::index_at(&mut sim, dist.path());
    runs_then_skips(&repo, &mut sim);
}

#[test]
fn go() {
    let repo = planned(support::go::files(": { cache: false }"));
    let mut sim = support::go::github_simulator(&repo);
    let _releases = support::go::releases(&mut sim);
    runs_then_skips(&repo, &mut sim);
}

#[test]
fn temurin() {
    let repo = planned(support::java::files_for("github", "ubuntu-latest", ""));
    let (mut sim, _releases) = support::java::github_simulator(&repo);
    runs_then_skips(&repo, &mut sim);
}
