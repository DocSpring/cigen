use super::*;
use crate::planner::PLAN_JOB;

fn job_with_sources(id: &str, sources: &[&str]) -> JobDefinition {
    JobDefinition {
        id: id.to_string(),
        image: "rust:latest".to_string(),
        source_files: sources.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

#[test]
fn builder_job_does_not_receive_download_step() {
    let job = job_with_sources("build_cigen", &[]);
    let commands = Default::default();
    let context = Context {
        default_branch: "main".to_string(),
        commands: &commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_flag: String::new(),
        install: crate::context::Install::Job("build_cigen".into()),
        workflow_working_directory: false,
        merge_queue: false,
        workflow_permissions: None,
        workflow_env_text: String::new(),
        pass_store: None,
        act_node: false,
        planner_sparse: Default::default(),
        gate_names: Default::default(),
        planner_runners: Default::default(),
    };
    let rendered = render_job(
        &job,
        &context,
        std::slice::from_ref(&job),
        cigen_from(&job, std::slice::from_ref(&job), Some("build_cigen")),
        None,
        &Default::default(),
    )
    .unwrap();

    let steps_key = Value::String("steps".into());
    let step_values: Vec<Value> = rendered
        .get(&steps_key)
        .and_then(Value::as_sequence)
        .cloned()
        .unwrap_or_default();

    let name_key = Value::String("name".into());
    let names: Vec<String> = step_values
        .iter()
        .filter_map(Value::as_mapping)
        .filter_map(|mapping| mapping.get(&name_key))
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();

    assert!(names.contains(&"Checkout repository".to_string()));
    assert!(
        !names
            .iter()
            .any(|name| name == "Download cigen binary" || name == "Prepare cigen binary")
    );
}

fn job_mode_context(
    commands: &std::collections::BTreeMap<String, CommandDefinition>,
) -> Context<'_> {
    Context {
        default_branch: "main".to_string(),
        commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_flag: String::new(),
        install: Install::Job("build_cigen".into()),
        pass_store: None,
        workflow_working_directory: false,
        merge_queue: false,
        workflow_permissions: None,
        workflow_env_text: String::new(),
        act_node: false,
        planner_sparse: Default::default(),
        gate_names: Default::default(),
        planner_runners: Default::default(),
    }
}

fn windows_job(id: &str) -> JobDefinition {
    JobDefinition {
        id: id.to_string(),
        config_id: id.to_string(),
        image: "windows-latest".to_string(),
        skip_mode: "planner".to_string(),
        ..Default::default()
    }
}

fn has_step(job: &Mapping, name: &str) -> bool {
    job.get("steps")
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten()
        .any(|step| step.get("name").and_then(Value::as_str) == Some(name))
}

/// The install job builds cigen on Linux; a Windows runner can't run that build, so a
/// Windows job neither downloads it nor waits for the job that builds it.
#[test]
fn a_windows_job_takes_no_cigen_from_a_linux_install_job() {
    let mut builder = job_with_sources("build_cigen", &[]);
    builder.config_id = "build_cigen".into();
    let mut by_runs_on = job_with_sources("windows_arm", &[]);
    by_runs_on.config_id = "windows_arm".into();
    by_runs_on
        .extra
        .insert("runs-on".into(), "windows-11-arm".into());
    let mut linux = job_with_sources("lint", &[]);
    linux.config_id = "lint".into();
    let jobs = vec![builder, windows_job("windows"), by_runs_on, linux];
    let commands = Default::default();
    let context = job_mode_context(&commands);
    let mapping = build_jobs_mapping(&jobs, &context, "cigen_gate".into()).unwrap();
    for id in ["windows", "windows_arm"] {
        let job = mapping.get(id).and_then(Value::as_mapping).unwrap();
        assert!(job.get("needs").is_none(), "{id}: {job:?}");
        assert!(!has_step(job, "Download cigen binary"), "{id}");
        assert!(!has_step(job, "Prepare cigen binary"), "{id}");
    }
    let lint = mapping.get("lint").and_then(Value::as_mapping).unwrap();
    assert_eq!(
        lint.get("needs"),
        Some(&Value::Sequence(vec!["build_cigen".into()]))
    );
    assert!(has_step(lint, "Download cigen binary"));
}

/// The planner (and the gate's `needs`) see the same: a Windows job doesn't wait for the
/// install job.
#[test]
fn the_planner_does_not_make_a_windows_job_wait_for_the_install_job() {
    let mut builder = job_with_sources("build_cigen", &[]);
    builder.config_id = "build_cigen".into();
    let mut test = job_with_sources("test", &["src/**"]);
    test.config_id = "test".into();
    test.skip_flow = true;
    test.skip_mode = "planner".into();
    let jobs = vec![builder, test, windows_job("windows")];
    let commands = Default::default();
    let context = job_mode_context(&commands);
    let mapping = build_jobs_mapping(&jobs, &context, "cigen_gate".into()).unwrap();
    let plan = serde_yaml::to_string(mapping.get(PLAN_JOB).unwrap()).unwrap();
    assert!(plan.contains("--needs test=build_cigen"), "{plan}");
    assert!(!plan.contains("windows=build_cigen"), "{plan}");
    assert!(
        plan.contains("--always 'windows=it has no inputs to check'"),
        "{plan}"
    );
}

/// A Windows job with inputs would run the Linux cigen in its hash step: refused, with what
/// to do instead.
#[test]
fn a_windows_job_with_inputs_in_job_mode_is_an_error() {
    let mut builder = job_with_sources("build_cigen", &[]);
    builder.config_id = "build_cigen".into();
    let mut windows = windows_job("windows");
    windows.source_files = vec!["src/**".into()];
    windows.skip_flow = true;
    let jobs = vec![builder, windows];
    let commands = Default::default();
    let context = job_mode_context(&commands);
    let error = build_jobs_mapping(&jobs, &context, "cigen_gate".into())
        .unwrap_err()
        .to_string();
    assert!(error.contains("job 'windows' runs on Windows"), "{error}");
    assert!(error.contains("remove its `inputs`"), "{error}");
    assert!(error.contains("`cigen_install`"), "{error}");
}

/// Which runners can take the install job's build.
mod runners;

/// No job saves its outputs where a pass store's plan never looks, even if the config's check
/// missed it.
#[test]
fn artifacts_with_a_pass_store_are_refused() {
    let commands = Default::default();
    let mut context = job_mode_context(&commands);
    context.install = Install::Release {
        version: "0.0.0".into(),
    };
    context.pass_store = Some(crate::context::PassStore {
        url: "https://passes.example.com".into(),
        generation: 0,
        s3: None,
    });
    let mut build = windows_job("build");
    build.image = String::new();
    build.artifacts = vec!["dist".into()];
    let error = build_jobs_mapping(&[build], &context, "cigen_gate".into())
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("job 'build' lists `artifacts:` in a config with a `pass_store`"),
        "{error}"
    );
}
