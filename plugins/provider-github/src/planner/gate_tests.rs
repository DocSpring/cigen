use super::super::Planning;
use crate::context::{Context, Install, PassStore};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

pub(super) fn context(pass_store: Option<PassStore>) -> Context<'static> {
    static COMMANDS: BTreeMap<String, cigen::plugin::protocol::CommandDefinition> = BTreeMap::new();
    Context {
        default_branch: "main".to_string(),
        commands: &COMMANDS,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_flag: String::new(),
        install: Install::Release {
            version: "0.2.0".into(),
        },
        workflow_working_directory: false,
        merge_queue: false,
        workflow_permissions: None,
        workflow_env_text: String::new(),
        pass_store,
        act_node: false,
        planner_sparse: Default::default(),
        gate_names: Default::default(),
        planner_runners: BTreeMap::new(),
    }
}

pub(super) fn job(id: &str) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        skip_mode: "planner".into(),
        skip_flow: true,
        ..JobDefinition::default()
    }
}

/// A job the planner leaves out: no inputs, so no skip flow.
fn left_out(id: &str, needs: &[&str]) -> JobDefinition {
    JobDefinition {
        id: id.into(),
        config_id: id.into(),
        skip_mode: "planner".into(),
        needs: needs.iter().map(|need| need.to_string()).collect(),
        ..JobDefinition::default()
    }
}

pub(super) fn steps(gate: &Mapping) -> &Vec<Value> {
    gate["steps"].as_sequence().unwrap()
}

pub(super) fn named<'g>(gate: &'g Mapping, name: &str) -> &'g Value {
    steps(gate)
        .iter()
        .find(|step| step["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("no step `{name}`: {gate:?}"))
}

#[test]
fn the_gate_needs_every_job_and_the_planner_and_checks_them_with_cigen() {
    let jobs = [job("build"), job("test"), left_out("images", &["build"])];
    let planning = Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let gate = planning.gate_job(&context(None)).unwrap();
    assert_eq!(gate["if"], Value::from("${{ always() }}"));
    assert_eq!(
        gate["needs"],
        Value::Sequence(vec![
            "build".into(),
            "test".into(),
            "images".into(),
            "cigen_plan".into()
        ])
    );

    let warn = &steps(&gate)[0];
    assert_eq!(
        warn["if"],
        Value::from("${{ contains(needs.*.outputs.cigen_unplanned, 'true') }}")
    );
    assert_eq!(warn["continue-on-error"], Value::Bool(true));
    assert!(
        warn["run"]
            .as_str()
            .unwrap()
            .starts_with("echo \"::warning title=Skipping was off::cigen_plan made no plan")
    );

    // cigen is installed on every run, and an install that fails never stops the steps after it.
    let install = &steps(&gate)[1];
    assert_eq!(install["if"], Value::from("${{ !cancelled() }}"));
    assert_eq!(install["continue-on-error"], Value::Bool(true));

    // One record step: each job's condition and hash reach it as a variable, and each save
    // reads the hash the step gave.
    let record = named(&gate, "Record the jobs that passed");
    assert_eq!(
        record["env"]["CIGEN_HASH_0"]
            .as_str()
            .unwrap()
            .split(" && ")
            .take(2)
            .collect::<Vec<_>>(),
        [
            "${{ needs.build.result == 'success'",
            "needs.build.outputs.cigen_passed == 'true'"
        ]
    );
    let save = named(&gate, "Save build");
    assert_eq!(
        save["if"],
        Value::from("steps.cigen_record.outputs.hash_0 != ''")
    );
    assert!(
        steps(&gate)
            .iter()
            .all(|step| step["name"].as_str() != Some("Record build")),
        "a record step per job"
    );

    let check = steps(&gate).last().unwrap();
    assert_eq!(check["name"], Value::from("Check the jobs' results"));
    assert_eq!(check["if"], Value::from("${{ !cancelled() }}"));
    let env = check["env"].as_mapping().unwrap();
    assert_eq!(
        env["CIGEN_GATE_RESULTS"],
        Value::from(
            "${{ format('{0},{1},{2}', needs.build.result, needs.test.result, needs.images.result) }}"
        )
    );
    assert_eq!(
        env["CIGEN_GATE_PLANS"],
        Value::from("${{ needs.cigen_plan.outputs.plans }}")
    );
    assert_eq!(
        env["CIGEN_GATE_PLANNER"],
        Value::from("${{ needs.cigen_plan.result }}")
    );
    // The check runs only after the gate's own install succeeded, never on whatever cigen the
    // runner had on its PATH.
    let install = steps(&gate)
        .iter()
        .find(|step| {
            step["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("Install cigen"))
        })
        .unwrap();
    assert_eq!(install["id"], Value::from("cigen_gate_install_0"));
    assert_eq!(
        env["CIGEN_GATE_INSTALLED"],
        Value::from("${{ steps.cigen_gate_install_0.outcome == 'success' }}")
    );
    let script = check["run"].as_str().unwrap();
    assert!(
        script.starts_with("if [ \"$CIGEN_GATE_INSTALLED\" != true ]; then"),
        "{script}"
    );
    assert!(!script.contains("command -v"), "{script}");
    assert!(script.contains("exit 1\nfi\ncigen gate-check"), "{script}");
    for job in ["build=plan", "test=plan", "images=never"] {
        assert!(script.contains(&format!("--job {job}")), "{script}");
    }
    // The planned jobs come from the command, never the environment.
    assert!(
        script.contains("--job build=plan --planned build"),
        "{script}"
    );
    assert!(
        script.contains("--job test=plan --planned test"),
        "{script}"
    );
    assert!(!script.contains("--planned images"), "{script}");
    // No job's result or outputs is ever written into the script.
    assert!(!script.contains("${{"), "{script}");
}

/// With a pass store, the gate records with one `cigen record`, `continue-on-error` and only
/// under a recording event, before the check that alone fails it; it gets the OIDC token.
#[test]
fn with_a_pass_store_the_gate_records_through_cigen_and_never_fails_on_it() {
    let jobs = [job("build"), job("test")];
    let planning = Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let store = PassStore {
        url: "https://store.example/cigen".into(),
        generation: 2,
        s3: None,
    };
    let gate = planning.gate_job(&context(Some(store))).unwrap();
    assert_eq!(gate["permissions"]["id-token"], Value::from("write"));
    let record = named(&gate, "Record the jobs that passed");
    assert_eq!(record["continue-on-error"], Value::Bool(true));
    assert_eq!(
        record["if"].as_str().unwrap(),
        format!(
            "env.ACT != 'true' && needs.cigen_plan.result == 'success' && {}",
            cigen::github_events::recording_event()
        )
    );
    for step in steps(&gate) {
        assert!(
            step.get("uses")
                .is_none_or(|uses| !uses.as_str().unwrap().contains("cache")),
            "{step:?}"
        );
    }
    let script = record["run"].as_str().unwrap();
    assert!(
        script.starts_with("cigen record --store-url https://store.example/cigen --generation 2"),
        "{script}"
    );
    assert!(script.contains("--job \"test=$CIGEN_HASH_1\""), "{script}");
    assert_eq!(
        record["env"]["CIGEN_HASH_0"],
        Value::from(
            "${{ needs.build.result == 'success' && needs.build.outputs.cigen_passed == 'true' && needs.build.outputs.cigen_hash != '' && needs.build.outputs.cigen_hash || '' }}"
        )
    );
    assert_eq!(
        steps(&gate).last().unwrap()["name"],
        Value::from("Check the jobs' results")
    );
}

/// Under `act` a bucket's record step doesn't run either (#323): the guard leads the trusted-push
/// condition.
#[test]
fn a_buckets_record_step_never_runs_under_act() {
    let jobs = [job("build")];
    let planning = Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let s3 = crate::context::S3Store {
        region: "auto".into(),
        endpoint: None,
        trusted_branches: vec!["main".into()],
        write_environment: "cigen-pass-write".into(),
    };
    let store = PassStore {
        url: "s3://bucket/cigen".into(),
        generation: 0,
        s3: Some(s3.clone()),
    };
    let gate = planning.gate_job(&context(Some(store))).unwrap();
    let record = named(&gate, "Record the jobs that passed");
    assert_eq!(
        record["if"].as_str().unwrap(),
        format!(
            "${{{{ env.ACT != 'true' && needs.cigen_plan.result == 'success' && {} }}}}",
            s3.trusted_push()
        )
    );
}

#[path = "gate_own_record_tests.rs"]
mod own_record;

/// A GitHub job key a module set (kache's write `environment`, named only on a push to the
/// default branch) doesn't keep its job from being handed on to `main` under a merge queue; the
/// same value in the job's own `github:` does (`queue_handed_on.rs`).
#[test]
fn a_modules_job_key_is_read_without_its_branch_test() {
    // As #504's kache writes it (module_kache's golden).
    let environment = "name: ${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) && github.event_name == 'push' && 'kache-write' || '' }}\ndeployment: false\n";
    let handed_on = |module_set: bool| {
        let mut built = job("build");
        built.extra.insert("environment".into(), environment.into());
        if module_set {
            built.module_job_keys.push("environment".into());
        }
        let jobs = [built];
        let planning = Planning::new(&jobs, None, "cigen_gate".into())
            .unwrap()
            .unwrap();
        let mut queue = context(None);
        queue.merge_queue = true;
        let gate = planning.gate_job(&queue).unwrap();
        named(&gate, "Record the jobs that passed")["env"]["CIGEN_HASH_0"]
            .as_str()
            .unwrap()
            .contains("queued_0")
    };
    assert!(handed_on(true));
    assert!(!handed_on(false));
}
