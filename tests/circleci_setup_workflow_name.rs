//! #1115: the setup config's one workflow is named `setup`. Named `main`, it read as a project's
//! own workflow, and a tool that settles a commit on its workflows treated the setup workflow's
//! pass as the pipeline's while the continued workflow still ran.

mod support;

use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

fn generated() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/build.yml",
            "image: cimg/base:current\ninputs: \"src/**\"\nsteps:\n  - run: sh src/build.sh\n",
        )
        .write("src/build.sh", "echo building\n")
        .generate();
    repo
}

fn workflow_names(text: &str) -> Vec<String> {
    let root: Value = serde_yaml::from_str(text).expect("the config parses");
    root.get("workflows")
        .and_then(Value::as_mapping)
        .map(|workflows| {
            workflows
                .keys()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_setup_configs_workflow_is_named_setup() {
    let repo = generated();
    let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    assert_eq!(workflow_names(&setup), ["setup"], "{setup}");
}

#[test]
fn no_generated_file_names_a_workflow_main() {
    let repo = generated();
    let dir = repo.path().join(".circleci");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    assert!(files.len() >= 2, "{files:?}");
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let names = workflow_names(&text);
        assert!(
            !names.iter().any(|name| name == "main"),
            "{} has a workflow named `main`: {names:?}",
            file.display()
        );
        for phrase in ["workflow `main`", "workflows.main", "workflow: main"] {
            assert!(!text.contains(phrase), "{} says {phrase}", file.display());
        }
    }
}
