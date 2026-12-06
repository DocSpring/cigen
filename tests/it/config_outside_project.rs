//! A config kept outside the project (`--config ../cigen.yml`) checks its modules against the
//! project, not against the directory the config file is in: the rust module needs the
//! project's `Cargo.toml`, and `path:` names a directory in the project.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        modules:
          - rust: { toolchain: stable }
        steps:
          - run: cargo test
      fuzz:
        image: ubuntu-latest
        inputs: ['fuzz/**']
        modules:
          - rust: { toolchain: nightly, path: fuzz }
        steps:
          - run: cargo fuzz build
";

/// A Rust project with a separate fuzz workspace, and a config in another directory.
fn project() -> (FixtureRepo, tempfile::TempDir) {
    let repo = FixtureRepo::new();
    repo.write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("src/lib.rs", "v1")
        .write("fuzz/Cargo.toml", "[package]\nname = \"demo-fuzz\"\n")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("README.md", "v2");
    repo.commit_at("c2: the README", START + DAY);
    repo.write("src/lib.rs", "v2");
    repo.commit_at("c3: the code", START + 2 * DAY);

    let elsewhere = tempfile::tempdir().expect("a directory for the config");
    std::fs::write(elsewhere.path().join("cigen.yml"), CONFIG).expect("write the config");
    (repo, elsewhere)
}

#[test]
fn replay_checks_a_config_from_elsewhere_against_the_replayed_repository() {
    let (repo, elsewhere) = project();
    let config = elsewhere.path().join("cigen.yml");
    let report = report(
        repo.path(),
        &["--last", "3", "--config", config.to_str().unwrap()],
        &[],
    );
    assert_eq!(counts(&report, "test"), (2, 1));
    assert_eq!(counts(&report, "fuzz"), (1, 2));
}

#[test]
fn hash_checks_a_config_from_elsewhere_against_the_base_dir() {
    let (repo, elsewhere) = project();
    let config = elsewhere.path().join("cigen.yml");
    let output = support::cigen()
        .args(["hash", "--job", "fuzz", "--config"])
        .arg(&config)
        .arg("--base-dir")
        .arg(repo.path())
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// CI's hash step fails at a commit the config's modules don't fit, so its jobs run there:
/// replay counts them as ran, not leaves the commit out (which would raise the rate).
#[test]
fn a_commit_the_modules_dont_fit_counts_every_job_as_ran() {
    let repo = FixtureRepo::new();
    repo.write("src/lib.rs", "v1").write("README.md", "v1");
    repo.commit_at("c1: no Cargo.toml yet", START);
    repo.write("README.md", "v2");
    repo.commit_at("c2: still none", START + DAY);
    repo.write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("fuzz/Cargo.toml", "[package]\nname = \"demo-fuzz\"\n");
    repo.commit_at("c3: Cargo.toml", START + 2 * DAY);
    for n in 3..=4 {
        repo.write("README.md", &format!("v{n}"));
        repo.commit_at(&format!("c{}: the README", n + 1), START + (n + 1) * DAY);
    }

    let elsewhere = tempfile::tempdir().expect("a directory for the config");
    let config = elsewhere.path().join("cigen.yml");
    std::fs::write(&config, CONFIG).expect("write the config");
    let report = report(
        repo.path(),
        &["--last", "5", "--config", config.to_str().unwrap()],
        &[],
    );
    assert_eq!(counts(&report, "test"), (3, 2));
    assert_eq!(counts(&report, "fuzz"), (3, 2));
    assert_eq!(report["totals"]["job_runs"], 10);
    for n in 0..2 {
        let error = report["commits"][n]["module_error"]
            .as_str()
            .unwrap_or_default();
        assert!(error.contains("Cargo.toml"), "commit {n}: {error}");
    }
    assert!(report["commits"][2]["module_error"].is_null());
}
