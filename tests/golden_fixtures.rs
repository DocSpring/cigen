//! Golden tests: every fixture under `integration_tests/` is generated into a temporary
//! directory and must match the output committed next to it exactly.
//!
//! After an intended change to generated output, refresh the committed files with:
//!
//! ```sh
//! CIGEN_UPDATE_GOLDEN=1 cargo test --test golden_fixtures
//! ```
//!
//! and review the diff before committing it.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;
use walkdir::WalkDir;

/// Each fixture, with the directories its generated output is committed in.
const FIXTURES: &[(&str, &[&str])] = &[
    ("circleci_node_simple_inline", &[".circleci"]),
    ("circleci_node_simple_split", &[".circleci"]),
    ("circleci_rails", &[".circleci"]),
    ("github_planner", &[".github"]),
    ("github_planner_runner", &[".github"]),
    ("github_planner_install", &[".github"]),
    ("module_node", &[".circleci", ".github"]),
    ("module_playwright", &[".github"]),
    ("module_kache", &[".circleci", ".github"]),
    ("module_ruby", &[".circleci", ".github"]),
    ("module_rust", &[".circleci", ".github"]),
    ("module_services", &[".circleci", ".github"]),
];

/// The output directories of a fixture.
fn output_dirs(name: &str) -> &'static [&'static str] {
    FIXTURES
        .iter()
        .find(|(fixture, _)| *fixture == name)
        .map(|(_, dirs)| *dirs)
        .unwrap_or_else(|| panic!("{name} isn't in FIXTURES"))
}

fn fixture_dir(name: &str) -> PathBuf {
    support::repo_root().join("integration_tests").join(name)
}

/// Generates a fixture into a fresh directory and returns its files, keyed by path relative
/// to the output directory.
fn generate(name: &str) -> BTreeMap<PathBuf, String> {
    let fixture = fixture_dir(name);
    let config = if fixture.join("cigen.yml").is_file() {
        "cigen.yml"
    } else {
        ".cigen"
    };
    let out = tempdir().expect("failed to create tempdir");
    support::cigen()
        .current_dir(&fixture)
        .env("CIGEN_SKIP_CIRCLECI_CLI", "1")
        .args(["generate", "--config", config, "--output"])
        .arg(out.path())
        .assert()
        .success();
    read_outputs(out.path(), name)
}

/// The committed output of a fixture, keyed like `generate`'s.
fn committed(name: &str) -> BTreeMap<PathBuf, String> {
    read_outputs(&fixture_dir(name), name)
}

fn read_outputs(root: &Path, name: &str) -> BTreeMap<PathBuf, String> {
    output_dirs(name)
        .iter()
        .flat_map(|dir| {
            read_tree(&root.join(dir))
                .into_iter()
                .map(move |(path, content)| (Path::new(dir).join(path), content))
        })
        .collect()
}

fn read_tree(root: &Path) -> BTreeMap<PathBuf, String> {
    if !root.exists() {
        return BTreeMap::new();
    }
    WalkDir::new(root)
        .into_iter()
        .map(|entry| entry.expect("failed to walk generated output"))
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| {
            let relative = entry
                .path()
                .strip_prefix(root)
                .expect("walked path is under its root")
                .to_path_buf();
            let content = fs::read_to_string(entry.path())
                .unwrap_or_else(|err| panic!("failed to read {}: {err}", entry.path().display()));
            (relative, content)
        })
        .collect()
}

#[test]
fn generated_output_matches_committed_fixtures() {
    let update = std::env::var("CIGEN_UPDATE_GOLDEN").is_ok_and(|value| value == "1");
    let mut mismatches = Vec::new();

    for (name, dirs) in FIXTURES {
        let generated = generate(name);
        for dir in *dirs {
            assert!(
                generated.keys().any(|path| path.starts_with(dir)),
                "{name}: generate wrote nothing in {dir}"
            );
        }
        if generated == committed(name) {
            continue;
        }

        if update {
            for dir in *dirs {
                let _ = fs::remove_dir_all(fixture_dir(name).join(dir));
            }
            for (relative, content) in &generated {
                let path = fixture_dir(name).join(relative);
                fs::create_dir_all(path.parent().expect("output file has a parent")).unwrap();
                fs::write(&path, content).unwrap();
            }
        } else {
            mismatches.push(name.to_string());
        }
    }

    assert!(
        mismatches.is_empty(),
        "generated output differs from the committed files in: {}\n\
         If the change is intended, run `CIGEN_UPDATE_GOLDEN=1 cargo test --test golden_fixtures` \
         and review the diff.",
        mismatches.join(", ")
    );
}

#[test]
fn generation_is_deterministic() {
    for (name, _) in FIXTURES {
        assert_eq!(
            generate(name),
            generate(name),
            "{name}: two runs produced different output"
        );
    }
}

#[test]
fn split_and_inline_configs_generate_the_same_output() {
    assert_eq!(
        generate("circleci_node_simple_split"),
        generate("circleci_node_simple_inline"),
        "the split and inline forms of the same config should generate identical files"
    );
}
