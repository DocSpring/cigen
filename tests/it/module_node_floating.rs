//! A loose Node version end to end, in mockci (#115): on GitHub a new release in Node's index
//! that the version takes in reruns the job, and a run that couldn't reach the index records a
//! pass no later run matches. On CircleCI the job's image, with an exact tag, decides: a new tag
//! reruns the job, and a new release in the index doesn't.

use crate::support;

use cigen_mockci::{Event, PipelineReport, Simulator};
use support::node_floating::{fixture, github_simulator, index_at, publish};
use support::skip::{WORKFLOW, push, simulator, tests_ran};

#[test]
fn github_reruns_when_a_new_release_matches_the_loose_version() {
    let repo = fixture("github", "ubuntu-latest");
    let mut sim = github_simulator(&repo);
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.11.0"]);
    index_at(&mut sim, dist.path());
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // Node 22.12.0 ships; nothing in the repository changes.
    publish(dist.path(), &["v22.12.0", "v22.11.0"]);
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "a new Node 22 must rerun the job\n{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

#[test]
fn github_never_matches_a_pass_recorded_offline() {
    let repo = fixture("github", "ubuntu-latest");
    let mut sim = github_simulator(&repo);
    let missing = tempfile::tempdir().unwrap();
    index_at(&mut sim, missing.path());
    let sha = repo.commit("initial");
    let offline = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&offline), "{offline}");
    let offline = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&offline), "offline, every run runs\n{offline}");

    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.11.0"]);
    index_at(&mut sim, dist.path());
    let online = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&online),
        "a pass recorded offline must not match a resolved hash\n{online}"
    );
}

fn circleci_run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

#[test]
fn circleci_reruns_on_a_new_image_tag_and_not_on_a_new_release() {
    let repo = fixture("circleci", "cimg/node:22.11.0");
    let mut sim = simulator(&repo);
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.11.0"]);
    index_at(&mut sim, dist.path());
    let sha = repo.commit("initial");
    assert!(circleci_run(&mut sim, &sha).ran("test"));
    assert!(!circleci_run(&mut sim, &sha).ran("test"));

    // The image, not the index, decides which Node runs.
    publish(dist.path(), &["v22.12.0", "v22.11.0"]);
    let report = circleci_run(&mut sim, &sha);
    assert!(!report.ran("test"), "{report}");

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &std::fs::read_to_string(repo.path().join(".cigen/workflows/ci/jobs/test.yml"))
            .unwrap()
            .replace("cimg/node:22.11.0", "cimg/node:22.12.0"),
    )
    .generate();
    let newer = repo.commit("Node 22.12.0");
    let report = circleci_run(&mut sim, &newer);
    assert!(
        report.ran("test"),
        "a new image must rerun the job\n{report}"
    );
}
