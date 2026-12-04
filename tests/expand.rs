//! `cigen expand`: one `cigen.yml` document that loads to the same config as the original.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

fn configs_in_repo() -> Vec<PathBuf> {
    let root = support::repo_root();
    let mut dirs = vec![root.join(".cigen")];
    for entry in fs::read_dir(root.join("integration_tests")).unwrap() {
        let dir = entry.unwrap().path().join(".cigen");
        if dir.is_dir() {
            dirs.push(dir);
        }
    }
    dirs.sort();
    dirs
}

fn expand(config: &Path, format: &str) -> String {
    let output = support::cigen()
        .args(["expand", "--format", format, "--config"])
        .arg(config)
        .output()
        .unwrap();
    assert!(output.status.success(), "{config:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A project with the same files as `project` (linked), but no config, so an expanded
/// `cigen.yml` written there loads with its modules checked against the files they use.
fn beside(project: &Path) -> tempfile::TempDir {
    let copy = tempdir().unwrap();
    for entry in fs::read_dir(project).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if [".cigen", "cigen.yml", ".git", "target"].contains(&name.to_str().unwrap_or_default()) {
            continue;
        }
        std::os::unix::fs::symlink(entry.path(), copy.path().join(&name)).unwrap();
    }
    copy
}

#[test]
fn an_expanded_directory_loads_to_the_same_config() {
    for dir in configs_in_repo() {
        let original = cigen::config::load(&dir).unwrap();
        let expanded = expand(&dir, "yaml");

        let project = beside(dir.parent().unwrap());
        let file = project.path().join("cigen.yml");
        fs::write(&file, &expanded).unwrap();
        assert_eq!(
            cigen::config::load(&file).unwrap(),
            original,
            "{}",
            dir.display()
        );

        // Expanding the single file again changes nothing.
        assert_eq!(expand(&file, "yaml"), expanded, "{}", dir.display());
    }
}

#[test]
fn json_is_the_same_document() {
    for dir in configs_in_repo() {
        let yaml: serde_yaml::Value = serde_yaml::from_str(&expand(&dir, "yaml")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&expand(&dir, "json")).unwrap();
        assert_eq!(
            serde_json::to_value(yaml).unwrap(),
            json,
            "{}",
            dir.display()
        );
    }
}

#[test]
fn an_invalid_config_is_not_expanded() {
    let project = tempdir().unwrap();
    fs::write(
        project.path().join("cigen.yml"),
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        stpes: []\n",
    )
    .unwrap();
    let output = support::cigen()
        .current_dir(project.path())
        .arg("expand")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("did you mean `steps`?"), "{stderr}");
}
