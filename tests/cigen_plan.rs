//! `cigen plan`: hashes for a setup job, and the CircleCI config to continue with.

mod support;

use serde_yaml::Value;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = r#"provider: circleci
workflows:
  ci:
    jobs:
      build:
        inputs: ["src/**"]
        steps: [{ run: make }]
      test:
        needs: build
        inputs: ["tests/**"]
        steps: [{ run: make test }]
"#;

fn cigen(repo: &Path, args: &[&str]) -> std::process::Output {
    let output = support::cigen()
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    output
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn hashes_match_cigen_hash_and_a_job_it_cant_hash_gets_a_value_nothing_matches() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "one\n")
        .write("tests/a.rs", "a\n");
    repo.commit("initial");
    let path = repo.path();
    cigen(
        path,
        &[
            "plan",
            "--hash-dir",
            "hashes",
            "--job",
            "build",
            "--job",
            "test=abcd",
            "--job",
            "nope",
        ],
    );
    let read = |job: &str| std::fs::read_to_string(path.join("hashes").join(job)).unwrap();
    // CircleCI's cache key is the file's checksum, and a job writes its own file with
    // `printf '%s' "$JOB_HASH"`: the hash without `cigen hash`'s newline.
    let hash = |args: &[&str]| stdout(&cigen(path, args)).trim_end().to_string();
    assert_eq!(read("build"), hash(&["hash", "--job", "build"]));
    assert_eq!(
        read("test"),
        hash(&["hash", "--job", "test", "--modules-digest", "abcd"])
    );
    assert!(read("nope").starts_with("unplanned-"), "{}", read("nope"));

    repo.write("src/lib.rs", "two\n");
    repo.commit("change build's input");
    let before = read("build");
    cigen(
        path,
        &[
            "plan",
            "--hash-dir",
            "hashes",
            "--job",
            "build",
            "--job",
            "test=abcd",
        ],
    );
    assert_ne!(read("build"), before, "a changed input changes the hash");
}

/// A job in a subdirectory gets a file in a subdirectory, an id that would leave the directory
/// gets nothing, and neither stops the other jobs being hashed.
#[test]
fn ids_with_slashes_get_subdirectories_and_none_leave_the_hash_dir() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/lib.rs", "one\n");
    repo.commit("initial");
    let path = repo.path();
    let output = cigen(
        path,
        &[
            "plan",
            "--hash-dir",
            "out/hashes",
            "--job",
            "group/nested",
            "--job",
            "../escaped",
            "--job",
            "/abs",
            "--job",
            "build",
        ],
    );
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(path.join("out/hashes/group/nested").is_file(), "{log}");
    assert!(!path.join("out/escaped").exists(), "{log}");
    assert!(log.contains("`../escaped` isn't a job id"), "{log}");
    assert!(log.contains("`/abs` isn't a job id"), "{log}");
    assert!(path.join("out/hashes/build").is_file(), "{log}");
}

const MAIN: &str = r#"version: '2.1'
jobs:
  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }
  test: { docker: [{ image: cimg/base:current }], steps: [{ run: make test }] }
  lint: { docker: [{ image: cimg/base:current }], steps: [{ run: make lint }] }
  cigen_gate:
    docker: [{ image: cimg/base:current }]
    environment: { CIGEN_GATE_JOBS: build test lint }
    steps: [{ run: echo gate }]
workflows:
  ci:
    jobs:
      - build
      - test: { requires: [build] }
      - lint
      - cigen_gate:
          requires: [{ build: terminal }, { test: terminal }, { lint: terminal }]
"#;

/// Plans `MAIN` with `passed` jobs and returns the planned config.
fn plan(passed: &[&str], main: &str) -> (Value, String) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.yml"), main).unwrap();
    std::fs::create_dir(dir.path().join("passed")).unwrap();
    for job in passed {
        std::fs::write(dir.path().join("passed").join(job), "").unwrap();
    }
    let output = cigen(
        dir.path(),
        &[
            "plan",
            "--circleci-continue",
            "main.yml",
            "--passed",
            "passed",
            "--output",
            "planned.yml",
        ],
    );
    let text = std::fs::read_to_string(dir.path().join("planned.yml")).unwrap();
    let log = format!(
        "{}{}",
        stdout(&output),
        String::from_utf8_lossy(&output.stderr)
    );
    (
        serde_yaml::from_str(&text).unwrap_or(Value::Null),
        format!("{log}\n{text}"),
    )
}

fn workflow_jobs(config: &Value) -> Vec<String> {
    config["workflows"]["ci"]["jobs"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|entry| match entry {
            Value::String(name) => name.clone(),
            Value::Mapping(map) => map.keys().next().unwrap().as_str().unwrap().to_string(),
            _ => panic!(),
        })
        .collect()
}

#[test]
fn passed_jobs_leave_the_config_and_the_gate_checks_only_the_rest() {
    let (config, log) = plan(&["lint"], MAIN);
    assert_eq!(
        workflow_jobs(&config),
        ["build", "test", "cigen_gate"],
        "{log}"
    );
    let gate = &config["workflows"]["ci"]["jobs"][2]["cigen_gate"]["requires"];
    assert_eq!(
        serde_yaml::to_string(gate).unwrap(),
        "- build: terminal\n- test: terminal\n",
        "{log}"
    );
    assert_eq!(
        config["jobs"]["cigen_gate"]["environment"]["CIGEN_GATE_JOBS"], "build test",
        "{log}"
    );
    assert!(log.contains("skipping lint"), "{log}");
}

#[test]
fn a_passed_job_stays_while_a_job_that_requires_it_runs() {
    let (config, log) = plan(&["build"], MAIN);
    assert_eq!(
        workflow_jobs(&config),
        ["build", "test", "lint", "cigen_gate"],
        "{log}"
    );
    let (config, log) = plan(&["build", "test"], MAIN);
    assert_eq!(workflow_jobs(&config), ["lint", "cigen_gate"], "{log}");
    assert!(
        config["workflows"]["ci"]["jobs"][1]["cigen_gate"]["requires"]
            .as_sequence()
            .unwrap()
            .len()
            == 1,
        "{log}"
    );
}

#[test]
fn a_config_it_cant_plan_is_continued_unchanged() {
    for main in [
        "not: [valid",
        "version: 2.1\njobs: {}\n",
        "version: 2.1\nworkflows:\n  ci:\n    jobs: [only]\n",
    ] {
        let passed: &[&str] = if main.contains("only") {
            &["only"]
        } else {
            &[]
        };
        let (_, log) = plan(passed, main);
        assert!(log.ends_with(main), "unchanged: {log}");
        if main.contains("only") {
            assert!(log.contains("every job runs"), "{log}");
        }
    }
}

/// `plan --hash-dir` has no `--matrix`, so a job running GitHub's own matrix gets the job's
/// hash, which matches none of its entries': it says so.
#[test]
fn a_job_running_githubs_matrix_gets_a_warning() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        github:\n          strategy:\n            matrix:\n              rust: [stable, nightly]\n        steps:\n          - run: cargo test\n      lint:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          - run: cargo clippy\n",
    )
    .write("src/lib.rs", "one\n");
    repo.commit("initial");
    let output = cigen(
        repo.path(),
        &[
            "plan",
            "--hash-dir",
            "hashes",
            "--job",
            "test",
            "--job",
            "lint",
        ],
    );
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(log.contains("job `test` runs a matrix"), "{log}");
    assert!(!log.contains("job `lint` runs"), "{log}");
}

/// Runs the job step's own commands (`JOB_HASH=$(cigen hash … | tr -d '\r')` and
/// `printf '%s' "$JOB_HASH" > <file>`) and compares the two files' checksums, as CircleCI's
/// `{{ checksum }}` would.
#[test]
fn plans_hash_file_has_the_checksum_of_the_one_the_job_writes() {
    use sha2::{Digest, Sha256};
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "one\n")
        .write("tests/a.rs", "a\n");
    repo.commit("initial");
    let path = repo.path();
    cigen(path, &["plan", "--hash-dir", "hashes", "--job", "build"]);
    let cigen_bin = assert_cmd::cargo::cargo_bin("cigen");
    let mut sh = std::process::Command::new("sh");
    // As in `support::cigen`: inside a git hook, GIT_DIR would point git at this repository.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            sh.env_remove(name);
        }
    }
    let status = sh
        .current_dir(path)
        .arg("-c")
        .arg(r#"set -eu; JOB_HASH=$("$CIGEN" hash --job build | tr -d '\r'); printf '%s' "$JOB_HASH" > job_hash"#)
        .env("CIGEN", &cigen_bin)
        .status()
        .unwrap();
    assert!(status.success());
    let checksum =
        |file: &str| hex::encode(Sha256::digest(std::fs::read(path.join(file)).unwrap()));
    assert_eq!(checksum("hashes/build"), checksum("job_hash"));
}

/// Two instances of a cigen `matrix:` job share a config id; `--matrix` gives each its entry.
const MATRIX: &str = r#"provider: circleci
workflows:
  ci:
    jobs:
      build:
        matrix:
          os: [linux, mac]
        inputs: ["src/${{ matrix.os }}/**"]
        steps: [{ run: make }]
"#;

#[test]
fn matrix_instances_hash_as_cigen_hash_matrix_does() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", MATRIX)
        .write("src/linux/a", "linux\n")
        .write("src/mac/a", "mac\n");
    repo.commit("initial");
    let path = repo.path();
    let linux = r#"{"os":"linux"}"#;
    let mac = r#"{"os":"mac"}"#;
    cigen(
        path,
        &[
            "plan",
            "--hash-dir",
            "hashes",
            "--job",
            "build-linux:build",
            "--matrix",
            &format!("build-linux={linux}"),
            "--job",
            "build-mac:build",
            "--matrix",
            &format!("build-mac={mac}"),
        ],
    );
    for (name, entry) in [("build-linux", linux), ("build-mac", mac)] {
        let planned = std::fs::read_to_string(path.join("hashes").join(name)).unwrap();
        let hashed = stdout(&cigen(path, &["hash", "--job", "build", "--matrix", entry]));
        assert_eq!(planned, hashed.trim(), "{name}");
    }
    let one = std::fs::read_to_string(path.join("hashes/build-linux")).unwrap();
    let other = std::fs::read_to_string(path.join("hashes/build-mac")).unwrap();
    assert_ne!(one, other);
}

#[test]
fn a_matrix_entry_for_no_job_is_an_error() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", MATRIX);
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args([
            "plan",
            "--hash-dir",
            "hashes",
            "--job",
            "build-linux:build",
            "--matrix",
            r#"build-windows={"os":"windows"}"#,
        ])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("names no `--job`"),
        "{output:?}"
    );
}
