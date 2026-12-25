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
    let deploy = job("deploy", "${{ vars.DEPLOY_RUNNER }}", &[]);
    let mut ship = job("ship", "ubuntu-latest", &[("environment", "production")]);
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

    assert_eq!(ids(&shared.with_own(&jobs[0], &jobs)), ids(&shared));
    assert_eq!(ids(&shared.with_own(&jobs[2], &jobs)), ids(&shared));
    assert_eq!(
        ids(&shared.with_own(&jobs[1], &jobs)),
        [
            ("build", "${{ toJSON(vars.RUNNER) }}"),
            ("lane", "${{ toJSON(matrix.os) }}")
        ]
    );
    assert_eq!(
        ids(&shared.with_own(&jobs[3], &jobs)),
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
    let own = RunsOn::default().with_own(&job, std::slice::from_ref(&job));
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
    assert_eq!(ids(&shared.with_own(&jobs[0], &jobs)), ids(&shared));
    assert_eq!(
        ids(&shared.with_own(&jobs[1], &jobs)),
        [
            ("build", "${{ toJSON(vars.RUNNER) }}"),
            ("lane", "${{ toJSON(matrix.os) }}")
        ]
    );
}

/// A job that needs a separate runner, directly or through another job, passes the value its
/// direct needs publish, with a value used once when they publish none (#1019).
#[test]
fn a_separate_runner_is_forwarded_to_the_jobs_that_need_it() {
    let lane = job(
        "lane",
        "${{ needs.pick.result == 'success' && 'a' || 'b' }}",
        &[],
    );
    let mut test = job("test", "ubuntu-latest", &[]);
    test.needs = vec!["lane".into()];
    let mut report = job("report", "ubuntu-latest", &[]);
    report.needs = vec!["test".into(), "lane".into()];
    // `test` before `lane`, so the carriers come in id order, not `jobs` order.
    let jobs = vec![test, lane, report];
    let fallback = cigen::planning::runners::USED_ONCE_RUNNER_EXPRESSION;
    assert_eq!(
        ids(&RunsOn::of(&jobs).with_own(&jobs[0], &jobs)),
        [(
            "lane",
            format!("${{{{ needs.lane.outputs.cigen_runs_on_0 || {fallback} }}}}").as_str()
        )]
    );
    assert_eq!(
        ids(&RunsOn::of(&jobs).with_own(&jobs[2], &jobs)),
        [(
            "lane",
            format!(
                "${{{{ needs.lane.outputs.cigen_runs_on_0 || needs.test.outputs.cigen_runs_on_0 || {fallback} }}}}"
            )
            .as_str()
        )]
    );
}

/// Each job that a job hashing in its own run needs publishes the separate runners it covers:
/// its own value, or what its direct needs publish; a GitHub matrix publishes a value used once.
/// Where nothing after it hashes (a release workflow), it publishes nothing.
#[test]
fn jobs_publish_the_runner_values_they_carry() {
    let outputs = |job: &JobDefinition, jobs: &[JobDefinition]| {
        let mut map = serde_yaml::Mapping::new();
        super::add_runner_outputs(job, jobs, &mut map).unwrap();
        serde_yaml::to_string(&map).unwrap()
    };
    let lane = job("lane", "${{ matrix.os }}", &[]);
    let mut test = job("test", "ubuntu-latest", &[]);
    test.needs = vec!["lane".into()];
    test.skip_flow = true;
    let mut report = job("report", "ubuntu-latest", &[]);
    report.needs = vec!["test".into()];
    report.skip_flow = true;
    let jobs = vec![lane, test, report];
    let published = outputs(&jobs[0], &jobs);
    assert!(
        published.contains("cigen_runs_on_0: ${{ toJSON(matrix.os) }}"),
        "{published}"
    );
    let published = outputs(&jobs[1], &jobs);
    assert!(
        published.contains("cigen_runs_on_0: ${{ needs.lane.outputs.cigen_runs_on_0 }}"),
        "{published}"
    );
    assert_eq!(
        outputs(&jobs[2], &jobs),
        "{}\n",
        "nothing after `report` hashes"
    );

    let unread: Vec<JobDefinition> = jobs
        .iter()
        .cloned()
        .map(|mut job| {
            job.skip_flow = false;
            job
        })
        .collect();
    for job in &unread {
        assert_eq!(outputs(job, &unread), "{}\n", "{}: nothing hashes", job.id);
    }

    let matrix = job(
        "lane",
        "${{ matrix.os }}",
        &[("strategy", "matrix:\n  os: [a, b]")],
    );
    let mut after = job("after", "ubuntu-latest", &[]);
    after.needs = vec!["lane".into()];
    after.skip_flow = true;
    let published = outputs(&matrix, &[matrix.clone(), after]);
    assert!(published.contains("github.run_id"), "{published}");
}
