//! The `java` module end to end on CircleCI, in mockci: the same caches as on GitHub, and a
//! restored Maven repository that never holds the project's own artifacts.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::java::*;

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

#[test]
fn circleci_never_hands_the_build_an_old_sibling() {
    let repo = fixture_for("circleci", "cimg/openjdk:21.0.5", "");
    let mut sim = circleci_simulator(&repo);
    let first = repo.commit("initial");
    let report = run(&mut sim, &first);
    assert!(report.ran("test"), "{report}");
    let log = &report.job("test").step(BUILD).log;
    assert!(
        log.contains("lib built from the workspace: hello from the first lib"),
        "{report}"
    );

    repo.write("lib/src/Greeting.txt", "hello from the second lib\n");
    let second = repo.commit("change lib");
    let report = run(&mut sim, &second);
    assert!(report.ran("test"), "{report}");
    let log = &report.job("test").step(BUILD).log;
    assert!(log.contains("dep from the local repository"), "{report}");
    assert!(
        log.contains("app linked against: hello from the second lib"),
        "the build must see the commit's lib, not a SNAPSHOT from the cache\n{report}"
    );
    assert!(log.contains("util from the local repository"), "{report}");
    assert!(!log.contains("restored: "), "{report}");
    // dep's record of the repository it came from stays, so only that repository may serve it.
    assert!(
        log.contains("dep's origin record from the local repository"),
        "_remote.repositories must survive the clean-up\n{report}"
    );
}
