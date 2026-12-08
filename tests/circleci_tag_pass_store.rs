//! A tag pipeline with an HTTP pass store (`pass_store: { url }`) on CircleCI: it looks nothing
//! up, its job leaves no hash for the gate, and the gate records nothing, while a pipeline of
//! `main` records as always. `tests/circleci_tag_pipelines.rs` covers the cache's routes.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use cigen_passstore::PassStore;
use support::fixture_repo::FixtureRepo;

const ORG: &str = "6f1c0a3e-0000-4000-8000-000000000001";
const PROJECT: &str = "6f1c0a3e-0000-4000-8000-0000000000aa";

fn setup() -> (PassStore, FixtureRepo, Simulator, String) {
    let store = PassStore::start().unwrap();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\npass_store:\n  url: {}\nworkflows:\n  ci:\n    triggers:\n      pushes: [main]\n      tags: ['v**']\n    jobs:\n      build:\n        image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - run: {{ name: Build, command: sh src/build.sh }}\n",
            store.url()
        ),
    )
    .write("src/build.sh", "echo building\n")
    .generate();
    let name = repo.path().file_name().unwrap().to_string_lossy();
    store.add_circleci_project(ORG, PROJECT, &format!("github.com/mockci/{name}"));
    store.set_circleci_default_branch(PROJECT, "main");
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .circleci_ids(ORG, PROJECT)
        .oidc_provider(store.oidc());
    (store, repo, sim, sha)
}

fn run(sim: &mut Simulator, event: &Event) -> PipelineReport {
    let report = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

#[test]
fn a_tag_pipeline_records_nothing_in_the_store() {
    let (store, _repo, mut sim, sha) = setup();
    let main = Event::Push {
        branch: "main".into(),
        sha: sha.clone(),
    };
    assert!(run(&mut sim, &main).ran("build"));
    assert_eq!(store.passes().len(), 1);
    for tag in ["v1.0.0", "v1.0.1"] {
        let event = Event::TagPush {
            tag: tag.into(),
            sha: sha.clone(),
        };
        let report = run(&mut sim, &event);
        assert!(report.ran("build"), "{tag}: {report}");
        for (job, step) in [("build", "Mark pass"), ("cigen_gate", "Record passes")] {
            let log = &report.job(job).step(step).log;
            assert!(
                log.contains("A tag pipeline records no pass."),
                "{job}: {log}"
            );
        }
        assert_eq!(store.passes().len(), 1, "{tag}: {report}");
    }
    assert!(!run(&mut sim, &main).ran("build"));
}
