//! How the planner treats a job by its runner: a job on a Windows runner that isn't GitHub-hosted,
//! or one whose runner cigen can't resolve, checks its own pass instead of being planned. A job
//! on a GitHub-hosted Windows image is planned, hashed with that image's checkout settings.
use super::*;
use crate::planner::PLAN_JOB;

/// In a `skip: planner` workflow a self-hosted Windows job is left to check its own pass, exactly
/// as a `skip: in_job` job is: the same `needs`, `if`, steps and outputs, the same `--always` and
/// `--needs` in the plan, and no `Record` in the gate. It never gets a hash from the plan. A job
/// on a hosted Windows image is planned, and hashed as on Windows (`--github-windows-job`).
#[test]
fn a_self_hosted_windows_job_is_planned_like_an_in_job_one() {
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
    let self_hosted = |mut job: JobDefinition| {
        job.extra
            .insert("runs-on".into(), "[self-hosted, windows]".into());
        job
    };
    let mut lint = job("lint", "ubuntu-latest", "planner");
    lint.needs.clear();
    let jobs = vec![
        lint,
        self_hosted(job("winjob_x", "windows-latest", "planner")),
        self_hosted(job("ownjob_x", "windows-latest", "in_job")),
        job("linjob_x", "ubuntu-latest", "in_job"),
        job("hosted_x", "windows-latest", "planner"),
    ];
    let commands = Default::default();
    let context = Context {
        default_branch: "main".to_string(),
        commands: &commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_flag: String::new(),
        install: Install::Release {
            version: "9.9.9".into(),
        },
        pass_store: None,
        workflow_working_directory: false,
        merge_queue: false,
        workflow_permissions: None,
        workflow_env_text: String::new(),
        act_node: true,
        planner_sparse: Default::default(),
        gate_names: Default::default(),
        planner_runners: Default::default(),
    };
    let mapping = build_jobs_mapping(&jobs, &context, "cigen_gate".into()).unwrap();
    let text = serde_yaml::to_string(&mapping).unwrap();
    assert!(!text.contains("hash_winjob_x"), "{text}");
    assert!(!text.contains("Record winjob_x"), "{text}");

    // Apart from its name, the Windows job is the in-job one on Windows, whose install, act
    // Node and record steps run the shared scripts (`.github/cigen/.gitattributes` keeps them
    // LF there).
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
    let (own, own_runs) = rendered("ownjob_x");
    assert_eq!(windows, own);
    assert_eq!(windows_runs, own_runs);
    assert_eq!(
        windows_runs,
        [
            "sh \"$GITHUB_WORKSPACE/.github/cigen/install.sh\" 9.9.9\n",
            "sh \"$GITHUB_WORKSPACE/.github/cigen/act-node.sh\"\n",
            "sh \"$GITHUB_WORKSPACE/.github/cigen/record.sh\" JOB\n",
        ]
    );
    // On Linux the in-job job checks its pass with cigen's skip actions, which install the
    // release themselves.
    let linux = serde_yaml::to_string(mapping.get("linjob_x").unwrap()).unwrap();
    assert!(
        linux.contains("uses: ./.github/cigen/skip-start\n")
            && linux.contains("cigen-version: 9.9.9\n"),
        "{linux}"
    );
    assert!(!linux.contains("Install cigen"), "{linux}");

    let plan = serde_yaml::to_string(mapping.get(PLAN_JOB).unwrap()).unwrap();
    assert!(plan.contains("--github-job lint"), "{plan}");
    assert!(!plan.contains("--github-job winjob_x"), "{plan}");
    assert!(
        plan.contains(&format!(
            "--always \"winjob_x={}\"",
            WINDOWS_REASON.replace('`', "\\`")
        )),
        "{plan}"
    );
    assert!(plan.contains("--needs winjob_x=lint"), "{plan}");
    assert!(plan.contains("--needs ownjob_x=lint"), "{plan}");
    assert!(
        plan.contains("--github-job 'hosted_x#0:hosted_x'"),
        "{plan}"
    );
    assert!(plan.contains("--github-windows-job hosted_x"), "{plan}");
    assert!(!plan.contains("--github-windows-job lint"), "{plan}");
}

/// A runner cigen can't resolve, an expression or a runner group without labels, might be
/// Windows, so the planner leaves that job out too.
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
        // A runner group without labels can hold Windows runners.
        job("pool", &[("runs-on", "{group: big}")]),
    ];
    let commands = Default::default();
    let context = Context {
        default_branch: "main".to_string(),
        commands: &commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_flag: String::new(),
        install: Install::Release {
            version: "9.9.9".into(),
        },
        pass_store: None,
        workflow_working_directory: false,
        merge_queue: false,
        workflow_permissions: None,
        workflow_env_text: String::new(),
        act_node: false,
        planner_sparse: Default::default(),
        gate_names: Default::default(),
        planner_runners: Default::default(),
    };
    let mapping = build_jobs_mapping(&jobs, &context, "cigen_gate".into()).unwrap();
    let plan = serde_yaml::to_string(mapping.get(PLAN_JOB).unwrap()).unwrap();
    assert!(plan.contains("--github-job lint"), "{plan}");
    assert!(!plan.contains("--github-job deploy"), "{plan}");
    assert!(
        plan.contains("deploy=its runner is an expression or a runner group cigen can"),
        "{plan}"
    );
    assert!(!plan.contains("--github-job pool"), "{plan}");
    assert!(
        plan.contains("pool=its runner is an expression or a runner group cigen can"),
        "{plan}"
    );
}

/// The planner and the gate run on the workflow's `planner: { runs_on }`, one label as a string
/// and several as a list, and on `ubuntu-latest` when it sends none. The jobs keep their own.
#[test]
fn the_planner_and_the_gate_share_the_workflows_planner_runner() {
    let job = JobDefinition {
        id: "lint".into(),
        config_id: "lint".into(),
        image: "rust:latest".into(),
        workflow: "ci".into(),
        source_files: vec!["src/**".into()],
        skip_flow: true,
        skip_mode: "planner".into(),
        ..Default::default()
    };
    let commands = Default::default();
    let cases: [(&[&str], Value); 3] = [
        (&[], Value::from("ubuntu-latest")),
        (
            &["blacksmith-4vcpu-ubuntu-2404"],
            Value::from("blacksmith-4vcpu-ubuntu-2404"),
        ),
        (
            &["self-hosted", "linux"],
            Value::Sequence(vec!["self-hosted".into(), "linux".into()]),
        ),
    ];
    for (labels, runs_on) in cases {
        let context = Context {
            default_branch: "main".to_string(),
            commands: &commands,
            services: Mapping::new(),
            workflow_defaults: Mapping::new(),
            config_flag: String::new(),
            install: Install::Release {
                version: "9.9.9".into(),
            },
            workflow_working_directory: false,
            merge_queue: false,
            workflow_permissions: None,
            workflow_env_text: String::new(),
            pass_store: None,
            act_node: false,
            planner_sparse: Default::default(),
            gate_names: Default::default(),
            planner_runners: [(
                "ci".to_string(),
                labels.iter().map(|label| label.to_string()).collect(),
            )]
            .into(),
        };
        let mapping =
            build_jobs_mapping(std::slice::from_ref(&job), &context, "cigen_gate".into()).unwrap();
        for id in [PLAN_JOB, "cigen_gate"] {
            assert_eq!(mapping[id]["runs-on"], runs_on, "{id}: {labels:?}");
        }
        assert_eq!(mapping["lint"]["runs-on"], Value::from("ubuntu-latest"));
    }
}
