//! Which jobs `cigen generate` warns about when `artifacts:` hands nothing on.
use super::super::Planning;
use cigen::plugin::protocol::JobDefinition;

fn job(id: &str, needs: &[&str]) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        skip_mode: "planner".into(),
        skip_flow: true,
        needs: needs.iter().map(|need| need.to_string()).collect(),
        ..JobDefinition::default()
    }
}

fn messages(jobs: &[JobDefinition]) -> Vec<String> {
    Planning::new(jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap()
        .artifact_warnings("ci")
        .into_iter()
        .map(|warning| {
            assert_eq!(warning.code, super::CODE);
            warning.message
        })
        .collect()
}

fn build_and_test() -> Vec<JobDefinition> {
    let mut build = job("build", &[]);
    build.artifacts = vec!["dist".into()];
    vec![build, job("test", &["build"])]
}

#[test]
fn outputs_that_reach_their_job_warn_about_nothing() {
    assert!(messages(&build_and_test()).is_empty());
}

#[test]
fn a_producer_in_a_container_hands_its_outputs_to_no_job() {
    let mut jobs = build_and_test();
    jobs[0].image = "rust:latest".into();
    let messages = messages(&jobs);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("job `build` lists `artifacts:`, but it doesn't run on a Linux runner outside a container, so cigen hands its outputs to no job"),
        "{messages:?}"
    );
}

#[test]
fn a_job_in_a_container_takes_no_outputs() {
    let mut jobs = build_and_test();
    jobs[1].image = "rust:latest".into();
    let messages = messages(&jobs);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("job `test` needs `build`, which lists `artifacts:`, but it doesn't run on a Linux runner outside a container, so it runs without `build`'s outputs"),
        "{messages:?}"
    );
}

#[test]
fn a_job_whose_if_decides_for_itself_takes_no_outputs() {
    let mut jobs = build_and_test();
    jobs[1].extra.insert("if".into(), "always()".into());
    let messages = messages(&jobs);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].contains(
            "job `test` needs `build`, which lists `artifacts:`, but its `if` decides for itself"
        ),
        "{messages:?}"
    );
}
