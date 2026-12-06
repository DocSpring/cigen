use super::{header, owned, owned_files};

fn generated(config_file: &str) -> String {
    format!("{}name: CI\n", header(config_file, ""))
}

#[test]
fn a_headed_workflow_or_circleci_config_from_this_config_is_owned() {
    let file = generated(".cigen");
    for path in [
        ".github/workflows/ci.yml",
        ".github/workflows/docs.yaml",
        ".circleci/config.yml",
        ".circleci/main.yml",
    ] {
        assert!(owned(path, &file, ".cigen"), "{path}");
    }
}

#[test]
fn a_file_without_the_header_or_from_another_config_is_never_owned() {
    let hand_written = "name: Deploy\non: push\n";
    assert!(!owned(
        ".github/workflows/deploy.yml",
        hand_written,
        ".cigen"
    ));
    assert!(!owned(".circleci/config.yml", hand_written, ".cigen"));
    // The header further down, or naming another config, isn't cigen's for this config.
    let later = format!("# mine\n{}", generated(".cigen"));
    assert!(!owned(".github/workflows/ci.yml", &later, ".cigen"));
    assert!(!owned(
        ".github/workflows/ci.yml",
        &generated("cigen.yml"),
        ".cigen"
    ));
}

#[test]
fn only_workflows_and_circleci_configs_are_owned_by_their_header() {
    let file = generated(".cigen");
    for path in [
        ".github/workflows/nested/ci.yml",
        ".github/workflows/ci.json",
        ".github/actions/setup/action.yml",
        ".circleci/other.yml",
        "ci.yml",
    ] {
        assert!(!owned(path, &file, ".cigen"), "{path}");
    }
}

#[test]
fn everything_in_the_scripts_directory_is_owned() {
    assert!(owned(".github/cigen/prepare.sh", "#!/bin/sh\n", ".cigen"));
    assert!(owned(".github/cigen/deep/x", "", ".cigen"));
    assert!(!owned(".github/cigen-other/x", "", ".cigen"));
}

#[test]
fn owned_files_lists_only_cigens_files() {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, content: &str| {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    };
    write(".github/workflows/ci.yml", &generated(".cigen"));
    write(".github/workflows/deploy.yml", "name: Deploy\n");
    write(".github/workflows/other.yml", &generated("cigen.yml"));
    write(".github/cigen/prepare.sh", "#!/bin/sh\n");
    write(".github/cigen/sub/x.sh", "");
    write(".circleci/config.yml", &generated(".cigen"));
    write(".circleci/main.yml", "version: 2.1\n");
    assert_eq!(
        owned_files(dir.path(), ".cigen").unwrap(),
        [
            ".circleci/config.yml",
            ".github/cigen/prepare.sh",
            ".github/cigen/sub/x.sh",
            ".github/workflows/ci.yml",
        ]
    );
    let empty = tempfile::tempdir().unwrap();
    assert!(owned_files(empty.path(), ".cigen").unwrap().is_empty());
}
