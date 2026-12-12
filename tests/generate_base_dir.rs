//! `cigen generate --base-dir <dir>` generates a config for another project than the folder that
//! holds it (#421), with `validate`'s rules (`commands::project`): a config kept outside the
//! repository generates for the repository, and a monorepo package's config still generates for
//! its package from the root.

mod support;

use serde_json::Value;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// A job with the rust module, which needs the project's `Cargo.toml`.
const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
        modules: [{ rust: { toolchain: '1.85.0' } }]
        inputs: ['src/**']
        steps: [{ run: cargo build }]
";

fn rust_project(repo: &FixtureRepo, dir: &str) {
    let at = |file: &str| {
        if dir.is_empty() {
            file.to_string()
        } else {
            format!("{dir}/{file}")
        }
    };
    repo.write(&at("src/lib.rs"), "pub fn f() {}\n")
        .write(&at("Cargo.toml"), "[package]\nname = \"demo\"\n")
        .write(&at("Cargo.lock"), "# lock\n");
}

/// Runs `cigen generate --format json` in `dir`, returning the report.
fn generate(dir: &Path, args: &[&str]) -> Value {
    let output = support::cigen()
        .current_dir(dir)
        .args(["generate", "--format", "json"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
}

fn codes(report: &Value) -> Vec<&str> {
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|warning| warning["code"].as_str().unwrap())
        .collect()
}

#[test]
fn a_config_outside_the_repository_generates_for_base_dir() {
    let repo = FixtureRepo::new();
    rust_project(&repo, "");
    repo.commit("initial");
    let outside = tempfile::tempdir().unwrap();
    let config = outside.path().join("cigen.yml");
    std::fs::write(&config, CONFIG).unwrap();
    let report = generate(
        repo.path(),
        &["--config", config.to_str().unwrap(), "--base-dir", "."],
    );
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml"))
        .expect("the workflow is written in the repository");
    assert!(workflow.contains("hash-args: --job"), "{workflow}");
    assert!(
        repo.path()
            .join(".github/cigen/skip-start/action.yml")
            .is_file(),
        "the skip actions are written in the repository too"
    );
    assert!(!outside.path().join(".github").exists());
    // CI's checkout has no such config until it's copied in, and generate says so.
    let warning = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|warning| warning["code"] == "config_outside_base_dir")
        .unwrap_or_else(|| panic!("{report:#}"));
    assert!(
        warning["message"]
            .as_str()
            .unwrap()
            .ends_with("copy it to `./cigen.yml` before CI runs these workflows"),
        "{warning:#}"
    );
}

/// A package's config generates for its package from the root, with no `--base-dir`, exactly as
/// it does from inside the package.
#[test]
fn a_package_config_from_the_root_is_unchanged() {
    let repo = FixtureRepo::new();
    rust_project(&repo, "packages/x");
    repo.write("packages/x/cigen.yml", CONFIG);
    repo.commit("initial");
    let report = generate(repo.path(), &["--config", "packages/x/cigen.yml"]);
    assert!(
        !codes(&report).contains(&"config_outside_base_dir"),
        "{report:#}"
    );
    let path = repo.path().join("packages/x/.github/workflows/ci.yml");
    let from_root = std::fs::read_to_string(&path).expect("written for the package");
    assert!(!repo.path().join(".github").exists());
    std::fs::remove_dir_all(repo.path().join("packages/x/.github")).unwrap();
    generate(&repo.path().join("packages/x"), &["--config", "cigen.yml"]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), from_root);
}

/// A config in a folder of the project names itself by its path from the project's root, so CI's
/// `cigen hash` at the root finds it.
#[test]
fn a_config_inside_base_dir_is_named_from_its_root() {
    let repo = FixtureRepo::new();
    rust_project(&repo, "");
    repo.write("ci/cigen.yml", CONFIG);
    repo.commit("initial");
    let report = generate(
        repo.path(),
        &["--config", "ci/cigen.yml", "--base-dir", "."],
    );
    assert!(
        !codes(&report).contains(&"config_outside_base_dir"),
        "{report:#}"
    );
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(workflow.contains("--config ci/cigen.yml"), "{workflow}");
    // And `generate --check` with the same flags finds it up to date.
    let check = support::cigen()
        .current_dir(repo.path())
        .args([
            "generate",
            "--check",
            "--config",
            "ci/cigen.yml",
            "--base-dir",
            ".",
        ])
        .output()
        .unwrap();
    assert!(check.status.success(), "{check:?}");
    // Out of date, it gives the command that fixes it, with the same flags.
    let path = repo.path().join(".github/workflows/ci.yml");
    std::fs::write(&path, format!("{workflow}# edited\n")).unwrap();
    let check = support::cigen()
        .current_dir(repo.path())
        .args([
            "generate",
            "--check",
            "--config",
            "ci/cigen.yml",
            "--base-dir",
            ".",
        ])
        .output()
        .unwrap();
    assert!(!check.status.success(), "{check:?}");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    assert!(
        said.contains("cigen generate --config ci/cigen.yml --base-dir ."),
        "{said}"
    );
}
