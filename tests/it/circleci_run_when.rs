//! A CircleCI workflow's `run_when`, rendered as its `when:` and evaluated in mockci: the
//! workflow runs only when its pipeline parameter has the value the condition names.

use crate::support;

use cigen_mockci::{Event, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\ncircleci:\n  parameters:\n    deploy:\n      type: boolean\n      default: false\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        steps:\n          - run: echo build\n  release:\n    run_when:\n      - parameter: deploy\n        equals: true\n    jobs:\n      ship:\n        image: cimg/base:current\n        steps:\n          - run: echo ship\n";

#[test]
fn a_workflow_runs_only_when_its_parameter_condition_holds() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG).generate();
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let push = Event::Push {
        branch: "main".into(),
        sha,
    };
    let report = sim.run_circleci(&push).unwrap();
    assert!(report.ran("build") && !report.ran("ship"), "{report}");
    let mut parameters = serde_json::Map::new();
    parameters.insert("deploy".into(), serde_json::Value::Bool(true));
    let report = sim.run_circleci_with(&push, parameters).unwrap();
    assert!(report.ran("build") && report.ran("ship"), "{report}");
}
