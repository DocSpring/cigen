//! `cigen validate` looks files up in the project `generate` writes for, the folder that holds
//! the config, and `--base-dir` overrides it (#379). A config kept outside the repository, checked
//! against its own folder, saw no files: every exclude "removed nothing", and a module couldn't
//! find its project's files. `--base-dir .` names the repository, and validate says so.

mod support;

use serde_json::Value;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// `test`'s exclude removes `src/notes.md`; `stale`'s matches nothing in the repository.
const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: { include: ['src/**'], exclude: ['**/*.md'] }
        steps: [{ run: make test }]
      stale:
        image: ubuntu-latest
        inputs: { include: ['src/**'], exclude: ['**/*.txt'] }
        steps: [{ run: make test }]
      build:
        image: ubuntu-latest
        modules: [{ rust: { toolchain: '1.85.0' } }]
        inputs: ['src/**']
        steps: [{ run: cargo build }]
";

/// The repository, and a folder outside it that holds the config.
fn layout() -> (FixtureRepo, tempfile::TempDir) {
    let repo = FixtureRepo::new();
    repo.write("src/lib.rs", "pub fn f() {}\n")
        .write("src/notes.md", "notes\n")
        .write("docs/a.md", "a\n")
        .write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("Cargo.lock", "# lock\n");
    repo.commit("initial");
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("cigen.yml"), CONFIG).unwrap();
    (repo, outside)
}

fn validate(dir: &Path, args: &[&str]) -> Value {
    let output = support::cigen()
        .current_dir(dir)
        .args(["validate", "--format", "json"])
        .args(args)
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
}

/// The exclude warnings' messages; the report must be valid.
fn exclude_warnings(report: &Value) -> Vec<String> {
    assert_eq!(report["valid"], true, "{report:#}");
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "input_exclude")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

fn assert_only_the_stale_exclude(report: &Value) {
    let warnings = exclude_warnings(report);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    assert!(
        warnings[0].starts_with("job `stale`: exclude `**/*.txt` (in inputs) removes nothing"),
        "{}",
        warnings[0]
    );
}

#[test]
fn base_dir_dot_checks_an_outside_config_against_the_repository_here() {
    let (repo, outside) = layout();
    let config = outside.path().join("cigen.yml");
    let report = validate(
        repo.path(),
        &["--config", config.to_str().unwrap(), "--base-dir", "."],
    );
    assert_only_the_stale_exclude(&report);
}

/// Without `--base-dir`, an outside config is checked against its own folder, as `generate` would
/// write there, and validate says how to name the repository instead.
#[test]
fn without_base_dir_validate_points_to_it() {
    let (repo, outside) = layout();
    // Without the rust module, which would fail to load there.
    let config = outside.path().join("excludes.yml");
    std::fs::write(&config, CONFIG.split("      build:").next().unwrap()).unwrap();
    let report = validate(repo.path(), &["--config", config.to_str().unwrap()]);
    assert_eq!(exclude_warnings(&report).len(), 2, "{report:#}");
    let hints: Vec<&str> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "validate_base_dir")
        .map(|warning| warning["message"].as_str().unwrap())
        .collect();
    assert_eq!(hints.len(), 1, "{report:#}");
    assert!(
        hints[0].ends_with(&format!(
            "if it describes the repository here, run `cigen validate --config {} --base-dir .`",
            config.display()
        )),
        "{}",
        hints[0]
    );
    // From inside the config's folder, nothing to point to.
    let report = validate(outside.path(), &["--config", "excludes.yml"]);
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|warning| warning["code"] != "validate_base_dir"),
        "{report:#}"
    );
}

/// A config in a subdirectory (a monorepo's package) is checked against that subdirectory from
/// anywhere, as `generate` writes for it: from the root it gives the warnings it gives inside.
#[test]
fn a_package_config_is_checked_against_its_package_from_the_root() {
    let repo = FixtureRepo::new();
    repo.write("packages/x/cigen.yml", CONFIG)
        .write("packages/x/src/lib.rs", "pub fn f() {}\n")
        .write("packages/x/src/notes.md", "notes\n")
        .write("packages/x/Cargo.toml", "[package]\nname = \"x\"\n")
        .write("packages/x/Cargo.lock", "# lock\n")
        .write("README.md", "root\n");
    repo.commit("initial");
    let from_root = validate(repo.path(), &["--config", "packages/x/cigen.yml"]);
    assert_only_the_stale_exclude(&from_root);
    let inside = validate(&repo.path().join("packages/x"), &["--config", "cigen.yml"]);
    assert_eq!(from_root["warnings"], inside["warnings"]);
}

#[test]
fn base_dir_names_the_repository_from_anywhere() {
    let (repo, outside) = layout();
    let elsewhere = tempfile::tempdir().unwrap();
    let config = outside.path().join("cigen.yml");
    let report = validate(
        elsewhere.path(),
        &[
            "--config",
            config.to_str().unwrap(),
            "--base-dir",
            repo.path().to_str().unwrap(),
        ],
    );
    assert_only_the_stale_exclude(&report);
}

/// Without `--config`, the config is found in `--base-dir`, as for the other commands.
#[test]
fn the_config_is_found_in_base_dir() {
    let (repo, outside) = layout();
    std::fs::copy(
        outside.path().join("cigen.yml"),
        repo.path().join("cigen.yml"),
    )
    .unwrap();
    // From a folder with no config of its own.
    let elsewhere = tempfile::tempdir().unwrap();
    let report = validate(
        elsewhere.path(),
        &["--base-dir", repo.path().to_str().unwrap()],
    );
    assert_only_the_stale_exclude(&report);
}
