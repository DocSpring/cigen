//! A loose Node version end to end, in mockci (#115): on GitHub a new release in Node's index
//! that the version takes in reruns the job, and a run that couldn't reach the index records a
//! pass no later run matches. On CircleCI the job's image, with an exact tag, decides: a new tag
//! reruns the job, and a new release in the index doesn't.

mod support;

use cigen_mockci::{Event, PipelineReport, Simulator};
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture(provider: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: {image}\nmodules:\n  - node: {{ install: false, cache: false, package_manager: npm }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo tested\n"
            ),
        )
        .write(".nvmrc", "22\n")
        .write("package.json", "{ \"name\": \"demo\" }\n")
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    repo
}

/// Writes an `index.json` listing `versions`, newest first, all LTS releases of 22.
fn publish(dist: &Path, versions: &[&str]) {
    let entries: Vec<serde_json::Value> = versions
        .iter()
        .map(
            |version| serde_json::json!({ "version": version, "date": "2024-10-29", "lts": "Jod" }),
        )
        .collect();
    std::fs::write(
        dist.join("index.json"),
        serde_json::to_string(&entries).unwrap(),
    )
    .unwrap();
}

fn index_at(sim: &mut Simulator, dist: &Path) {
    sim.runner_env("CIGEN_NODE_DIST_URL", &format!("file://{}", dist.display()));
}

fn github_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("actions/setup-node", []);
    sim
}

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
