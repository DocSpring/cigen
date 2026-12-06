//! A job with a GitHub `environment` sees that environment's variables in `vars`, which the
//! planner doesn't, so it isn't planned when its hash covers a stated runner that reads `vars`.
use super::*;

fn job(id: &str, needs: &[&str], extra: &[(&str, &str)]) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        skip_mode: "planner".into(),
        skip_flow: true,
        image: "ubuntu-latest".into(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
        extra: extra
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        ..JobDefinition::default()
    }
}

fn stated(id: &str, needs: &[&str], runs_on: &str, environment: bool) -> JobDefinition {
    let mut extra = vec![("runs-on", runs_on)];
    if environment {
        extra.push(("environment", "production"));
    }
    JobDefinition {
        runner_platform: "linux".into(),
        ..job(id, needs, &extra)
    }
}

fn reasons(jobs: &[JobDefinition]) -> BTreeMap<String, Option<&'static str>> {
    workflow_planning(jobs, None)
        .unwrap()
        .reasons
        .into_iter()
        .map(|(id, reason)| (id.to_string(), reason))
        .collect()
}

const VARS: &str = "${{ vars.RUNNER || 'ubuntu-latest' }}";

#[test]
fn a_job_with_an_environment_and_a_runner_from_vars_is_left_out() {
    let got = reasons(&[stated("deploy", &[], VARS, true)]);
    assert_eq!(got["deploy"], Some(ENVIRONMENT_VARS_REASON));
}

#[test]
fn a_job_with_an_environment_that_needs_a_runner_from_vars_is_left_out() {
    let jobs = [
        stated("build", &[], VARS, false),
        job("middle", &["build"], &[]),
        job("deploy", &["middle"], &[("environment", "production")]),
    ];
    let got = reasons(&jobs);
    assert_eq!(got["build"], None);
    assert_eq!(got["middle"], None);
    assert_eq!(got["deploy"], Some(ENVIRONMENT_VARS_REASON));
}

#[test]
fn other_runners_and_jobs_without_an_environment_stay_planned() {
    let jobs = [
        stated("build", &[], VARS, false),
        // Reads only `github`, which an environment doesn't change.
        stated(
            "deploy",
            &[],
            "${{ github.ref == 'refs/heads/main' && 'ubuntu-24.04' || 'ubuntu-latest' }}",
            true,
        ),
        // An environment, but nothing it hashes reads `vars`.
        job("notify", &["deploy"], &[("environment", "production")]),
        // A runner from vars, and no environment.
        job("test", &["build"], &[]),
    ];
    let got = reasons(&jobs);
    assert!(got.values().all(Option::is_none), "{got:?}");
}
