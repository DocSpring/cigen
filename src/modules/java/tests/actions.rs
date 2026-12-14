//! The java module's local actions (`super::super::actions`): their digest is in the job's hash,
//! so an action that does something else reruns every job that uses it.
use crate::modules::expand::for_job;
use crate::modules::java::actions;
use crate::schema::{CigenConfig, Job};
use std::collections::BTreeMap;

/// The modules digest of a GitHub job with the java module, in the project `dir`.
fn digest(dir: &tempfile::TempDir) -> String {
    let job: Job = serde_yaml::from_str("modules: [java]\nsteps: []\n").unwrap();
    let config = CigenConfig {
        providers: vec!["github".to_string()],
        jobs: BTreeMap::from([("test".to_string(), job)]),
        ..Default::default()
    };
    for_job(&config, "test", dir.path()).unwrap().digest
}

#[test]
fn an_action_that_does_something_else_changes_the_jobs_hash() {
    let dir = super::maven(&[]);
    let before = digest(&dir);
    assert_eq!(digest(&dir), before, "the digest isn't stable");
    let after = actions::with_edit("    - run: echo more\n      shell: bash\n", || digest(&dir));
    assert_ne!(
        after, before,
        "java-restore changed, and the job's hash didn't: the job would skip"
    );
}

#[test]
fn each_action_file_is_named_and_marked_as_generated() {
    let files = actions::files();
    assert_eq!(
        files
            .iter()
            .map(|(path, _)| path.as_str())
            .collect::<Vec<_>>(),
        [
            ".github/cigen/java-restore/action.yml",
            ".github/cigen/java-save/action.yml"
        ]
    );
    for (path, content) in files {
        assert!(
            content.starts_with(crate::generated::SCRIPT_MARKER),
            "{path}"
        );
        // Every GitHub expression is one, never `${ x }`.
        assert!(!content.contains("${ "), "{path}:\n{content}");
    }
}

#[test]
fn a_root_project_leaves_the_key_files_to_the_action() {
    use crate::modules::Module;
    use crate::schema::Step;
    let restore = |params: &str, dir: &tempfile::TempDir| {
        let expansion = super::try_load(params, dir)
            .unwrap()
            .expand("github")
            .unwrap();
        expansion
            .before
            .into_iter()
            .find_map(|step| match step {
                Step::Uses(uses) if uses.uses == "./.github/cigen/java-restore" => Some(uses),
                _ => None,
            })
            .unwrap()
    };
    let root = super::maven(&[]);
    assert!(!restore("{}", &root).with.contains_key("maven-files"));
    // The action's own hashFiles is the one the inline key has.
    assert!(actions::restore_file().contains(&format!(
        "inputs.maven-files || hashFiles({}) }}}}",
        actions::root_key_files()
    )));
    let nested = super::project(&[
        ("app/.java-version", "21\n"),
        ("app/pom.xml", super::ROOT_POM),
        ("app/core/pom.xml", super::CHILD_POM),
    ]);
    let with = restore("{path: app}", &nested).with;
    assert!(
        with["maven-files"]
            .as_str()
            .unwrap()
            .contains("'app/**/pom.xml'"),
        "{with:?}"
    );
}
