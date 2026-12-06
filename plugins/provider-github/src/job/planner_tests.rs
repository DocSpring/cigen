//! How the planner treats a job by its runner: a Windows job, or one whose runner cigen can't
//! resolve, checks its own pass instead of being planned.
use super::*;

/// In a `skip: planner` workflow a Windows job is left to check its own pass, exactly as a
/// `skip: in_job` job is: the same `needs`, `if`, steps and outputs, the same `--always` and
/// `--needs` in the plan, and no `Record` in the gate. It never gets a hash from the plan.
#[test]
fn a_windows_job_is_planned_like_an_in_job_one() {
    use cigen::planning::WINDOWS_REASON;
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
        pass_store: None,
        workflow_working_directory: false,
    };
    let mapping = build_jobs_mapping(&jobs, &context, "cigen_gate".into()).unwrap();
    let text = serde_yaml::to_string(&mapping).unwrap();
    assert!(!text.contains("hash_winjob_x"), "{text}");
    assert!(!text.contains("Record winjob_x"), "{text}");

    // Apart from its runner, its name and the scripts its install, act Node and record steps
    // run (inline on Windows, where the checkout gives the shared files CRLF line endings), the
    // Windows job is the in-job one.
    const SCRIPT_STEPS: [&str; 3] = [
        "Install cigen 9.9.9",
        "Prepare Node runtime for actions",
        "Record job completion",
    ];
    let rendered = |id: &str| {
        let mut job = mapping.get(id).and_then(Value::as_mapping).unwrap().clone();
        job.remove("runs-on");
        let Some(Value::Sequence(steps)) = job.get_mut("steps") else {
            panic!("no steps")
        };
        let mut runs = Vec::new();
        for name in SCRIPT_STEPS {
            let step = steps
                .iter_mut()
                .find(|step| step["name"].as_str() == Some(name))
                .unwrap_or_else(|| panic!("no step `{name}`"));
            runs.push(step["run"].as_str().unwrap().replace(id, "JOB"));
            step["run"] = Value::String("SCRIPT".into());
        }
        (
            serde_yaml::to_string(&job).unwrap().replace(id, "JOB"),
            runs,
        )
    };
    let (windows, windows_runs) = rendered("winjob_x");
    let (linux, linux_runs) = rendered("ownjob_x");
    assert_eq!(windows, linux);
    assert!(
        windows_runs[0].contains("version=9.9.9\n"),
        "{windows_runs:?}"
    );
    assert!(
        windows_runs[1].contains("apt-get install"),
        "{windows_runs:?}"
    );
    assert!(
        windows_runs[2].contains("MARKER=.cigen/skip-cache/JOB/$HASH"),
        "{windows_runs:?}"
    );
    assert_eq!(
        linux_runs,
        [
            "sh \"$GITHUB_WORKSPACE/.github/cigen/install.sh\" 9.9.9\n",
            "sh \"$GITHUB_WORKSPACE/.github/cigen/act-node.sh\"\n",
            "sh \"$GITHUB_WORKSPACE/.github/cigen/record.sh\" JOB\n",
        ]
    );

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
        pass_store: None,
        workflow_working_directory: false,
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
