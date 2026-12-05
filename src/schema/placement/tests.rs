use super::*;
use crate::config::ErrorCode;

/// A config with one job, `test`, read from `job` (YAML), and `commands` (YAML, may be empty).
fn config(job: &str, commands: &str) -> CigenConfig {
    let job: Job = serde_yaml::from_str(job).unwrap();
    CigenConfig {
        jobs: BTreeMap::from([("test".to_string(), job)]),
        commands: if commands.is_empty() {
            BTreeMap::new()
        } else {
            serde_yaml::from_str(commands).unwrap()
        },
        ..Default::default()
    }
}

/// The messages of the config's placement errors.
fn errors(job: &str) -> Vec<String> {
    validate(&config(job, ""))
        .into_iter()
        .inspect(|error| assert_eq!(error.code, ErrorCode::ModulePlacement))
        .map(|error| error.message)
        .collect()
}

#[test]
fn a_marker_parses_as_all_or_a_list_and_nothing_else() {
    let step: Step = serde_yaml::from_str("modules: [ruby, node]").unwrap();
    assert_eq!(
        step,
        Step::Modules {
            modules: ModulePlacement::Names(vec!["ruby".into(), "node".into()])
        }
    );
    let step: Step = serde_yaml::from_str("modules: all").unwrap();
    assert!(matches!(
        step,
        Step::Modules {
            modules: ModulePlacement::All(_)
        }
    ));
    // It serializes as written, so the job's hash sees where it is.
    assert_eq!(
        serde_json::to_string(&step).unwrap(),
        r#"{"modules":"all"}"#
    );
    for bad in [
        "modules: some",
        "modules: { only: x }",
        "{ modules: [ruby], name: x }",
    ] {
        let error = serde_yaml::from_str::<Step>(bad).unwrap_err().to_string();
        assert!(error.contains("`- modules:`"), "{bad}: {error}");
    }
}

#[test]
fn a_valid_marker_has_no_errors() {
    for job in [
        "modules: [ruby]\nsteps:\n  - run: apt-get install x\n  - modules: [ruby]\n",
        "modules: [node, playwright]\nsteps:\n  - run: x\n  - modules: all\n",
        "modules: [node, playwright]\nsteps:\n  - modules: [node]\n  - run: x\n  - modules: [playwright]\n",
        "modules: [ruby]\nsteps:\n  - run: x\n",
    ] {
        assert_eq!(errors(job), Vec::<String>::new(), "{job}");
    }
}

#[test]
fn a_marker_must_place_modules_the_job_lists_once() {
    let unlisted = errors("modules: [ruby]\nsteps:\n  - modules: [node]\n");
    assert!(
        unlisted[0].contains("places module `node`, which it doesn't list"),
        "{unlisted:?}"
    );
    let twice =
        errors("modules: [ruby]\nsteps:\n  - modules: [ruby]\n  - run: x\n  - modules: all\n");
    assert!(twice[0].contains("places module `ruby` twice"), "{twice:?}");
    let none = errors("steps:\n  - modules: all\n");
    assert!(none[0].contains("lists no modules"), "{none:?}");
    let empty = errors("modules: [ruby]\nsteps:\n  - modules: []\n");
    assert!(empty[0].contains("names no module"), "{empty:?}");
}

#[test]
fn a_module_never_runs_before_one_it_needs() {
    // Placed before the module it needs.
    let placed_first = errors(
        "modules: [node, playwright]\nsteps:\n  - modules: [playwright]\n  - run: x\n  - modules: [node]\n",
    );
    assert!(
        placed_first[0].contains("runs module `playwright` at step 0, before `node`"),
        "{placed_first:?}"
    );
    // Left unplaced (so first) while the module it needs is placed later.
    let unplaced = errors("modules: [node, playwright]\nsteps:\n  - run: x\n  - modules: [node]\n");
    assert!(
        unplaced[0].contains("runs module `playwright` before the job's steps"),
        "{unplaced:?}"
    );
}

#[test]
fn a_marker_in_a_command_is_an_error() {
    let errors = validate(&config(
        "modules: [ruby]\nsteps:\n  - setup\n",
        "setup:\n  steps:\n    - modules: [ruby]\n",
    ));
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0]
            .message
            .contains("command `setup` has a `- modules:` step")
    );
}

#[test]
fn placements_name_each_listed_modules_step() {
    let job: Job = serde_yaml::from_str(
        "modules: [node, playwright, ruby]\nsteps:\n  - run: x\n  - modules: [node, playwright]\n",
    )
    .unwrap();
    assert_eq!(
        placements(&job),
        BTreeMap::from([("node", 1), ("playwright", 1)])
    );
}
