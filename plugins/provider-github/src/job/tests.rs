use super::*;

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
        commands: &commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_file: "cigen.yml".into(),
        config_flag: String::new(),
        install: crate::context::Install::Job("build_cigen".into()),
    };
    let rendered = render_job(
        &job,
        &context,
        cigen_from(&job, std::slice::from_ref(&job), Some("build_cigen")),
        None,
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
        commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_file: "cigen.yml".into(),
        config_flag: String::new(),
        install: Install::Job("build_cigen".into()),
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

/// A job in `cigen_install: job` mode, with `extra` keys (YAML strings) and maybe inputs.
fn job_mode_job(id: &str, image: &str, extra: &[(&str, &str)], inputs: bool) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        image: image.into(),
        extra: extra
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        source_files: if inputs {
            vec!["src/**".into()]
        } else {
            vec![]
        },
        skip_flow: inputs,
        skip_mode: "in_job".into(),
        ..Default::default()
    }
}

/// The workflow for `job` beside a Linux install job, or the generate error.
fn with_linux_builder(job: JobDefinition) -> Result<Mapping, String> {
    let builder = job_mode_job("build_cigen", "rust:latest", &[], false);
    let commands = Default::default();
    let context = job_mode_context(&commands);
    build_jobs_mapping(&[builder, job], &context, "cigen_gate".into()).map_err(|e| e.to_string())
}

const OS_MATRIX: (&str, &str) = ("strategy", "matrix:\n  os: [ubuntu-latest, windows-latest]");

/// A GitHub matrix whose entries pick the runner: the Windows entry can't run the Linux build,
/// so the job takes no cigen without inputs, and is an error with them.
#[test]
fn a_matrix_runner_with_a_windows_entry_takes_no_linux_cigen() {
    for image_or_runs_on in [("${{ matrix.os }}", None), ("", Some("${{ matrix.os }}"))] {
        let (image, runs_on) = image_or_runs_on;
        let mut extra = vec![OS_MATRIX];
        if let Some(runs_on) = runs_on {
            extra.push(("runs-on", runs_on));
        }
        let mapping = with_linux_builder(job_mode_job("cross", image, &extra, false)).unwrap();
        let job = mapping.get("cross").and_then(Value::as_mapping).unwrap();
        assert!(job.get("needs").is_none(), "{job:?}");
        assert!(!has_step(job, "Download cigen binary"), "{job:?}");

        let error = with_linux_builder(job_mode_job("cross", image, &extra, true)).unwrap_err();
        assert!(
            error.contains("job 'cross' runs on Windows and checks its inputs"),
            "{error}"
        );
    }
}

/// A runner cigen can't resolve might be Windows: with inputs it's an error saying how to fix it.
#[test]
fn a_runner_cigen_cant_resolve_with_inputs_is_an_error() {
    let runner = [("runs-on", "${{ inputs.runner }}")];
    let error = with_linux_builder(job_mode_job("deploy", "", &runner, true)).unwrap_err();
    assert!(
        error.contains(
            "job 'deploy' checks its inputs, but its runner is an expression cigen can't resolve"
        ),
        "{error}"
    );
    assert!(error.contains("Give it a runner label"), "{error}");
    let mapping = with_linux_builder(job_mode_job("deploy", "", &runner, false)).unwrap();
    let job = mapping.get("deploy").and_then(Value::as_mapping).unwrap();
    assert!(!has_step(job, "Download cigen binary"), "{job:?}");
}

/// macOS can't run a Linux build either.
#[test]
fn a_macos_job_with_inputs_cannot_take_linux_cigen() {
    let error = with_linux_builder(job_mode_job("mac", "macos-15", &[], true)).unwrap_err();
    assert!(
        error.contains("job 'mac' runs on macOS and checks its inputs, but the `cigen_install` job 'build_cigen' builds cigen on Linux"),
        "{error}"
    );
}

/// The error names the job the config has (whose `inputs` to remove), not a matrix instance.
#[test]
fn the_error_names_the_config_job() {
    let mut instance = job_mode_job("cgmatrix-windows-latest", "windows-latest", &[], true);
    instance.config_id = "cgmatrix".into();
    let error = with_linux_builder(instance).unwrap_err();
    assert!(error.contains("job 'cgmatrix' runs on Windows"), "{error}");
}

/// A runner group without labels names no OS: it counts as Linux, like a self-hosted runner
/// with only custom labels.
#[test]
fn a_runner_group_without_labels_takes_linux_cigen() {
    for runs_on in ["{group: big}", "[self-hosted, gpu]"] {
        let job = job_mode_job("big", "", &[("runs-on", runs_on)], true);
        let mapping = with_linux_builder(job).unwrap();
        let job = mapping.get("big").and_then(Value::as_mapping).unwrap();
        assert!(has_step(job, "Download cigen binary"), "{runs_on}: {job:?}");
    }
}

/// In a `skip: planner` workflow a Windows job is left to check its own pass, exactly as a
/// `skip: in_job` job is: the same `needs`, `if`, steps and outputs, the same `--always` and
/// `--needs` in the plan, and no `Record` in the gate. It never gets a hash from the plan.
#[test]
fn a_windows_job_is_planned_like_an_in_job_one() {
    use crate::planner::WINDOWS_REASON;
    let job = |id: &str, image: &str, mode: &str| JobDefinition {
        id: id.into(),
        config_id: id.into(),
        image: image.into(),
        needs: vec!["lint".into()],
        source_files: vec!["src/**".into()],
        skip_flow: true,
        skip_mode: mode.into(),
        ..Default::default()
    };
    let mut lint = job("lint", "ubuntu-latest", "planner");
    lint.needs.clear();
    let jobs = vec![
        lint,
        job("winjob_x", "windows-latest", "planner"),
        job("ownjob_x", "ubuntu-latest", "in_job"),
    ];
    let commands = Default::default();
    let context = Context {
        commands: &commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_file: "cigen.yml".into(),
        config_flag: String::new(),
        install: Install::Release {
            version: "9.9.9".into(),
        },
    };
    let mapping = build_jobs_mapping(&jobs, &context, "cigen_gate".into()).unwrap();
    let text = serde_yaml::to_string(&mapping).unwrap();
    assert!(!text.contains("hash_winjob_x"), "{text}");
    assert!(!text.contains("Record winjob_x"), "{text}");

    // Apart from its runner and name, the Windows job is the in-job one.
    let rendered = |id: &str| {
        let mut job = mapping.get(id).and_then(Value::as_mapping).unwrap().clone();
        job.remove("runs-on");
        serde_yaml::to_string(&job).unwrap().replace(id, "JOB")
    };
    assert_eq!(rendered("winjob_x"), rendered("ownjob_x"));

    let plan = serde_yaml::to_string(mapping.get(PLAN_JOB).unwrap()).unwrap();
    assert!(plan.contains("--github-job lint"), "{plan}");
    assert!(!plan.contains("--github-job winjob_x"), "{plan}");
    assert!(
        plan.contains(&format!("--always 'winjob_x={WINDOWS_REASON}'")),
        "{plan}"
    );
    assert!(plan.contains("--needs winjob_x=lint"), "{plan}");
    assert!(plan.contains("--needs ownjob_x=lint"), "{plan}");
}

/// A runner cigen can't resolve might be Windows, so the planner leaves that job out too.
#[test]
fn the_planner_leaves_out_a_job_whose_runner_it_cant_resolve() {
    let job = |id: &str, extra: &[(&str, &str)]| JobDefinition {
        id: id.into(),
        config_id: id.into(),
        image: "ubuntu-latest".into(),
        extra: extra
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        source_files: vec!["src/**".into()],
        skip_flow: true,
        skip_mode: "planner".into(),
        ..Default::default()
    };
    let jobs = vec![
        job("lint", &[]),
        job("deploy", &[("runs-on", "${{ inputs.runner }}")]),
    ];
    let commands = Default::default();
    let context = Context {
        commands: &commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_file: "cigen.yml".into(),
        config_flag: String::new(),
        install: Install::Release {
            version: "9.9.9".into(),
        },
    };
    let mapping = build_jobs_mapping(&jobs, &context, "cigen_gate".into()).unwrap();
    let plan = serde_yaml::to_string(mapping.get(PLAN_JOB).unwrap()).unwrap();
    assert!(plan.contains("--github-job lint"), "{plan}");
    assert!(!plan.contains("--github-job deploy"), "{plan}");
    assert!(
        plan.contains("deploy=its runner is an expression cigen can"),
        "{plan}"
    );
}
