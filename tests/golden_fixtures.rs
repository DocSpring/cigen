//! Golden tests: every fixture under `integration_tests/` is copied, without its generated
//! output, into a temporary directory and generated there, as a project generates its own CI,
//! and must match the output committed next to it exactly.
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
    ("circleci_pass_store", &[".circleci"]),
    ("circleci_flag_parameters", &[".circleci"]),
    ("circleci_outputs", &[".circleci"]),
    ("circleci_placements_local_clone", &[".circleci"]),
    ("circleci_placements_forced", &[".circleci"]),
    ("command_inputs", &[".circleci", ".github"]),
    ("github_planner", &[".github"]),
    ("github_outputs", &[".github"]),
    ("github_planner_runner", &[".github"]),
    ("github_planner_install", &[".github"]),
    ("github_http_pass_store", &[".github"]),
    ("github_s3_pass_store", &[".github"]),
    ("module_node", &[".circleci", ".github"]),
    ("module_apt", &[".circleci", ".github"]),
    ("module_playwright", &[".circleci", ".github"]),
    ("module_deno", &[".github"]),
    ("module_go", &[".github"]),
    ("module_java", &[".circleci", ".github"]),
    ("module_kache", &[".circleci", ".github"]),
    ("module_python", &[".github"]),
    ("module_ruby", &[".circleci", ".github"]),
    ("module_rust", &[".circleci", ".github"]),
    ("module_services", &[".circleci", ".github"]),
    ("services_command", &[".circleci", ".github"]),
    ("trusted_steps", &[".circleci", ".github"]),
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

/// The config a fixture keeps: `cigen.yml`, or the split `.cigen/` directory.
fn config_of(name: &str) -> &'static str {
    if fixture_dir(name).join("cigen.yml").is_file() {
        "cigen.yml"
    } else {
        ".cigen"
    }
}

/// A copy of a fixture in a temporary directory, without its committed output.
fn copy_fixture(name: &str) -> tempfile::TempDir {
    let fixture = fixture_dir(name);
    let out = tempdir().expect("failed to create tempdir");
    let outputs = output_dirs(name);
    for entry in WalkDir::new(&fixture).into_iter().filter_entry(|entry| {
        let relative = entry.path().strip_prefix(&fixture).unwrap();
        !outputs.iter().any(|dir| relative.starts_with(dir))
    }) {
        let entry = entry.expect("failed to walk the fixture");
        let target = out
            .path()
            .join(entry.path().strip_prefix(&fixture).unwrap());
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target).unwrap();
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
    out
}

/// Generates a fixture in a copy of it, without its committed output, and returns the files,
/// keyed by path relative to the project.
fn generate(name: &str) -> BTreeMap<PathBuf, String> {
    let out = copy_fixture(name);
    generate_in(out.path(), name)
}

/// Generates the fixture `name` copied into `dir` and returns the files it wrote.
fn generate_in(dir: &Path, name: &str) -> BTreeMap<PathBuf, String> {
    support::cigen()
        .current_dir(dir)
        .env("CIGEN_SKIP_CIRCLECI_CLI", "1")
        .args(["generate", "--config", config_of(name)])
        .assert()
        .success();
    read_outputs(dir, name)
}

/// Whether `generate --check` (with `extra`) passes in `dir`.
fn check_passes(dir: &Path, name: &str, extra: &[&str]) -> bool {
    support::cigen()
        .current_dir(dir)
        .env("CIGEN_SKIP_CIRCLECI_CLI", "1")
        .args(["generate", "--check", "--config", config_of(name)])
        .args(extra)
        .output()
        .expect("cigen runs")
        .status
        .success()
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

/// `generate --check --fast` leaves out only what never changes the generated files (#950), so
/// on every fixture it passes and fails where `--check` does: with the output just generated,
/// with a generated file changed, and with one missing. It checks against output it generates
/// itself, never the committed files: `CIGEN_UPDATE_GOLDEN=1` rewrites those while it runs.
#[test]
fn a_fast_check_agrees_with_the_full_check() {
    for (name, _) in FIXTURES {
        let dir = copy_fixture(name);
        let generated = generate_in(dir.path(), name);
        let both = |dir: &Path| {
            (
                check_passes(dir, name, &[]),
                check_passes(dir, name, &["--fast"]),
            )
        };
        assert_eq!(both(dir.path()), (true, true), "{name}: generated output");
        let (first, content) = generated.iter().next().expect("a generated file");
        let path = dir.path().join(first);
        fs::write(&path, format!("{content}# stale\n")).unwrap();
        assert_eq!(
            both(dir.path()),
            (false, false),
            "{name}: {} changed",
            first.display()
        );
        fs::remove_file(&path).unwrap();
        assert_eq!(
            both(dir.path()),
            (false, false),
            "{name}: {} missing",
            first.display()
        );
    }
}
