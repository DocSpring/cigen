//! Golden tests: every fixture under `integration_tests/` is generated into a temporary
//! directory and compared byte for byte with the output committed next to it.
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

const FIXTURES: &[&str] = &[
    "circleci_docker_build_layer_cache",
    "circleci_docker_build_minimal",
    "circleci_node_simple_inline",
    "circleci_node_simple_split",
    "circleci_rails",
];

/// The directory a fixture's generated output is committed in, relative to the fixture.
const OUTPUT_DIR: &str = ".circleci";

fn fixture_dir(name: &str) -> PathBuf {
    support::repo_root().join("integration_tests").join(name)
}

/// Generates a fixture into a fresh directory and returns its files, keyed by relative path.
fn generate(name: &str) -> BTreeMap<PathBuf, String> {
    let fixture = fixture_dir(name);
    let out = tempdir().expect("failed to create tempdir");
    support::cigen()
        .current_dir(&fixture)
        .env("CIGEN_SKIP_CIRCLECI_CLI", "1")
        .args(["generate", "--config", ".cigen", "--output"])
        .arg(out.path())
        .assert()
        .success();
    read_tree(&out.path().join(OUTPUT_DIR))
}

fn read_tree(root: &Path) -> BTreeMap<PathBuf, String> {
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

    for name in FIXTURES {
        let generated = generate(name);
        assert!(!generated.is_empty(), "{name}: generate wrote no files");

        let committed_root = fixture_dir(name).join(OUTPUT_DIR);
        let committed = read_tree(&committed_root);
        if generated == committed {
            continue;
        }

        if update {
            let _ = fs::remove_dir_all(&committed_root);
            for (relative, content) in &generated {
                let path = committed_root.join(relative);
                fs::create_dir_all(path.parent().expect("output file has a parent")).unwrap();
                fs::write(&path, content).unwrap();
            }
        } else {
            mismatches.push(format!("{name}/{OUTPUT_DIR}"));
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
    for name in FIXTURES {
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
