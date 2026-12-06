//! `cigen plan --hash-dir` with `--matrix`: each instance of a cigen `matrix:` job is hashed with
//! its entry, as its own hash step does with `cigen hash --matrix`.

use crate::support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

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
