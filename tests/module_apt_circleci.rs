//! The `apt` module on CircleCI, end to end in mockci: a changed package list reruns the job,
//! and another branch restores the `.deb` files `main` saved. The guard that stops the steps off
//! Linux is pinned by the module's unit tests.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::apt::*;

fn run_on(sim: &mut Simulator, branch: &str, sha: &str) -> PipelineReport {
    let report = sim
        .run_circleci(&Event::Push {
            branch: branch.into(),
            sha: sha.into(),
        })
        .expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

fn log(report: &PipelineReport) -> String {
    report.job("test").step(INSTALL_STEP).log.clone()
}

#[test]
fn a_changed_package_list_reruns_the_job() {
    let repo = apt_fixture("circleci", "[libfoo-dev]");
    let mut sim = apt_simulator(&repo);
    let first = repo.commit("initial");
    let report = run_on(&mut sim, "main", &first);
    assert!(report.ran("test"), "{report}");
    assert!(
        log(&report).contains("downloaded libfoo-dev 1.0"),
        "{report}"
    );
    assert!(
        !run_on(&mut sim, "main", &first).ran("test"),
        "an unchanged job skips"
    );

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &apt_job("[libfoo-dev, xvfb]"),
    )
    .generate();
    let listed = repo.commit("add xvfb");
    let report = run_on(&mut sim, "main", &listed);
    assert!(
        report.ran("test"),
        "a new package must rerun the job\n{report}"
    );
    assert!(log(&report).contains("downloaded xvfb 21.1"), "{report}");
}

#[test]
fn another_branch_restores_mains_packages() {
    let repo = apt_fixture("circleci", "[libfoo-dev]");
    let mut sim = apt_simulator(&repo);
    let first = repo.commit("initial");
    assert!(log(&run_on(&mut sim, "main", &first)).contains("downloaded libfoo-dev 1.0"));

    repo.write("src/main.sh", "echo feature\n");
    let changed = repo.commit("change");
    let report = run_on(&mut sim, "feature", &changed);
    assert!(report.ran("test"), "{report}");
    assert!(log(&report).contains("reused libfoo-dev 1.0"), "{report}");
}
