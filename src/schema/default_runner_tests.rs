use crate::schema::{CigenConfig, Job, RunnerLabels, WorkflowConfig};

/// A job as the loader gives it, with its workflow and whether it wrote `image:`.
fn job(yaml: &str) -> Job {
    let mut job: Job = serde_yaml::from_str(yaml).unwrap();
    job.workflow = Some("build".into());
    job.image_written = yaml.contains("image:");
    job
}

fn config() -> CigenConfig {
    let mut config = CigenConfig::default();
    config.workflows.insert(
        "build".into(),
        WorkflowConfig {
            runs_on: Some(RunnerLabels(vec!["ubuntu-24.04-arm".into()])),
            ..WorkflowConfig::default()
        },
    );
    config
        .workflows
        .insert("other".into(), WorkflowConfig::default());
    config
}

#[test]
fn a_job_without_a_runner_of_its_own_takes_the_workflows() {
    let config = config();
    for yaml in [
        "steps: []",
        "image: ''\nsteps: []",
        "image: rust:latest\nsteps: []",
    ] {
        let runner = config.default_runs_on(&job(yaml)).map(|labels| &labels.0);
        assert_eq!(
            runner,
            Some(&vec!["ubuntu-24.04-arm".to_string()]),
            "{yaml}"
        );
    }
}

#[test]
fn a_job_that_names_its_runner_keeps_it() {
    let config = config();
    for yaml in [
        "image: ubuntu-latest\nsteps: []",
        "image: macos-15\nsteps: []",
        "image: depot-ubuntu-24.04\nsteps: []",
        "image: ${{ matrix.os }}\nsteps: []",
        "github:\n  runs-on: self-hosted\nsteps: []",
        "image: rust:latest\ngithub:\n  runs-on: [self-hosted, linux]\nsteps: []",
    ] {
        assert_eq!(config.default_runs_on(&job(yaml)), None, "{yaml}");
    }
}

#[test]
fn a_workflow_without_runs_on_gives_none() {
    let config = config();
    let mut job = job("steps: []");
    job.workflow = Some("other".into());
    assert_eq!(config.default_runs_on(&job), None);
}
