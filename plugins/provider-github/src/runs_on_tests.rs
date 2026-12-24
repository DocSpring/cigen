//! Which jobs' resolved runners each hash step passes (STATUS known problem 46).
use super::RunsOn;
use cigen::plugin::protocol::JobDefinition;

fn job(id: &str, runs_on: &str, extra: &[(&str, &str)]) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        image: "ubuntu-latest".into(),
        extra: std::iter::once(("runs-on", runs_on))
            .chain(extra.iter().copied())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        ..Default::default()
    }
}

fn ids(runs_on: &RunsOn) -> Vec<(&str, &str)> {
    runs_on
        .0
        .iter()
        .map(|(id, value)| (id.as_str(), value.as_str()))
        .collect()
}

/// A runner every job can evaluate alike goes to every hash step; one reading `matrix`, or
/// `vars` beside an `environment` that covers it, goes only to its own; a literal runner to none.
#[test]
fn shared_runners_go_to_every_step_and_others_to_their_own() {
    let mut deploy = job("deploy", "${{ vars.DEPLOY_RUNNER }}", &[]);
    deploy.needs = vec!["ship".into()];
    let ship = job("ship", "ubuntu-latest", &[("environment", "production")]);
    let mut ship = ship;
    ship.needs = vec!["deploy".into()];
    let jobs = vec![
        job("build", "${{ vars.RUNNER }}", &[]),
        job("lane", "${{ matrix.os }}", &[]),
        job("plain", "ubuntu-latest", &[]),
        deploy,
        ship,
    ];
    let shared = RunsOn::of(&jobs);
    assert_eq!(ids(&shared), [("build", "${{ toJSON(vars.RUNNER) }}")]);

    assert_eq!(ids(&shared.with_own(&jobs[0])), ids(&shared));
    assert_eq!(ids(&shared.with_own(&jobs[2])), ids(&shared));
    assert_eq!(
        ids(&shared.with_own(&jobs[1])),
        [
            ("build", "${{ toJSON(vars.RUNNER) }}"),
            ("lane", "${{ toJSON(matrix.os) }}")
        ]
    );
    assert_eq!(
        ids(&shared.with_own(&jobs[3])),
        [
            ("build", "${{ toJSON(vars.RUNNER) }}"),
            ("deploy", "${{ toJSON(vars.DEPLOY_RUNNER) }}")
        ]
    );
}

/// A runner reading what GitHub doesn't give a `runs-on` (`env`, `steps`) gets a value used
/// once, so its job runs: it fails closed.
#[test]
fn an_unevaluable_runner_gets_a_value_used_once() {
    let job = job("odd", "${{ env.RUNNER }}", &[]);
    let own = RunsOn::default().with_own(&job);
    let [(id, value)] = ids(&own)[..] else {
        panic!("{own:?}");
    };
    assert_eq!(id, "odd");
    assert!(value.contains("${{ github.run_id }}"), "{value}");
    assert!(value.contains("${{ github.run_attempt }}"), "{value}");
}

/// A runner with a stated platform reading `matrix` can't go to every step, so it goes to its
/// own; one every job can evaluate is already among the shared values.
#[test]
fn a_stated_runner_reading_the_matrix_goes_to_its_own_step() {
    let mut lane = job("lane", "${{ matrix.os }}", &[]);
    lane.runner_platform = "linux-x64".into();
    let mut build = job("build", "${{ vars.RUNNER }}", &[]);
    build.runner_platform = "linux-x64".into();
    let jobs = vec![build, lane];
    let shared = RunsOn::of(&jobs);
    assert_eq!(ids(&shared), [("build", "${{ toJSON(vars.RUNNER) }}")]);
    assert_eq!(ids(&shared.with_own(&jobs[0])), ids(&shared));
    assert_eq!(
        ids(&shared.with_own(&jobs[1])),
        [
            ("build", "${{ toJSON(vars.RUNNER) }}"),
            ("lane", "${{ toJSON(matrix.os) }}")
        ]
    );
}
