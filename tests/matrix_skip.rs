//! A job that runs GitHub's own matrix (`github: { strategy: { matrix } }`) must give each entry
//! its own skip key. Otherwise an entry that failed reuses the pass of one that succeeded: a
//! false skip. This runs the generated hash step itself, once per entry, as GitHub would, and
//! plays the scenario out against a set of recorded passes; `tests/github_matrix_entries_skip.rs`
//! runs the whole workflow in mockci.

mod support;

use serde_yaml::Value;
use std::collections::BTreeSet;
use std::process::Command;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        github:
          strategy:
            fail-fast: false
            matrix:
              rust: [stable, nightly]
        steps:
          - run: cargo +${{ matrix.rust }} test
      lint:
        image: ubuntu-latest
        inputs: ['src/**']
        steps:
          - run: cargo clippy
";

/// GitHub's `toJSON(matrix)` for an entry: pretty-printed.
fn entry(rust: &str) -> String {
    format!("{{\n  \"rust\": \"{rust}\"\n}}")
}

fn workflow(repo: &FixtureRepo) -> Value {
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    serde_yaml::from_str(&text).unwrap()
}

/// Runs the job's generated "Compute source hash" step (in cigen's skip action) with bash, with
/// `CIGEN_MATRIX` set the way the step's `env` sets it on GitHub, and returns the skip key the
/// restore step looks up.
fn skip_key(repo: &FixtureRepo, job: &str, matrix: Option<&str>) -> String {
    let workflow = workflow(repo);
    let compute = &support::skip_actions::hash_step(repo.path(), &workflow, job);
    let output = tempfile::NamedTempFile::new().unwrap();
    // Its own `RUNNER_TEMP`, as each job has on GitHub: the step keeps its file-hash cache there,
    // and a shared fallback (`/tmp/cigen`) would mix every test's and every checkout's caches.
    let runner_temp = tempfile::tempdir().unwrap();
    let cigen_dir = assert_cmd::cargo::cargo_bin("cigen")
        .parent()
        .unwrap()
        .to_path_buf();
    let path = format!("{}:{}", cigen_dir.display(), std::env::var("PATH").unwrap());
    let mut command = Command::new("bash");
    command
        .args(["-c", compute["run"].as_str().unwrap()])
        .current_dir(repo.path())
        .env("PATH", path)
        .env("GITHUB_OUTPUT", output.path())
        .env("RUNNER_TEMP", runner_temp.path())
        .env("CIGEN_IMAGE_DIGESTS", support::image_digests_url());
    if let Some(Value::Mapping(env)) = compute.get("env") {
        for (name, value) in env {
            command.env(name.as_str().unwrap(), value.as_str().unwrap());
        }
    }
    for name in support::inherited_to_drop(&["GITHUB_OUTPUT", "GITHUB_WORKSPACE"]) {
        command.env_remove(name);
    }
    if let Some(matrix) = matrix {
        assert_eq!(
            compute["env"]["CIGEN_MATRIX"].as_str(),
            Some("${{ toJSON(matrix) }}")
        );
        command.env("CIGEN_MATRIX", matrix);
    }
    let result = command.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let outputs = std::fs::read_to_string(output.path()).unwrap();
    let hash = outputs
        .lines()
        .find_map(|line| line.strip_prefix("job_hash="))
        .expect("the hash step writes job_hash");
    let key = support::skip_actions::skip_key(repo.path(), &workflow, job)
        .replace("${{ runner.os }}", "Linux");
    key.replace("${{ steps.compute_hash.outputs.job_hash }}", hash)
}

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "pub fn f() {}\n")
        .write("README.md", "readme\n");
    support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .assert()
        .success();
    repo.commit("project");
    repo
}

#[test]
fn each_matrix_entry_has_its_own_skip_key() {
    let repo = repo();
    let stable = skip_key(&repo, "test", Some(&entry("stable")));
    let nightly = skip_key(&repo, "test", Some(&entry("nightly")));
    assert_ne!(stable, nightly);
    // The same entry gives the same key, so an entry still skips its own unchanged run.
    assert_eq!(stable, skip_key(&repo, "test", Some(&entry("stable"))));
}

#[test]
fn an_entry_that_failed_runs_again_when_another_passed() {
    let repo = repo();
    let mut passes = BTreeSet::new();

    // Commit A: stable passes and records its marker; nightly fails and records nothing.
    passes.insert(skip_key(&repo, "test", Some(&entry("stable"))));

    // Commit B changes nothing the job reads.
    repo.write("README.md", "changed\n");
    repo.commit("docs");
    assert!(
        !passes.contains(&skip_key(&repo, "test", Some(&entry("nightly")))),
        "nightly failed on A, so it must run on B"
    );
    assert!(
        passes.contains(&skip_key(&repo, "test", Some(&entry("stable")))),
        "stable passed on A with the same inputs, so it skips on B"
    );
}

#[test]
fn a_job_without_a_github_matrix_hashes_as_before() {
    let repo = repo();
    let workflow = workflow(&repo);
    let compute = support::skip_actions::hash_step(repo.path(), &workflow, "lint");
    assert!(compute["env"].get("CIGEN_MATRIX").is_none());
    assert!(
        !compute["env"]["CIGEN_HASH_ARGS"]
            .as_str()
            .unwrap()
            .contains("--matrix")
    );
    assert!(
        !skip_key(&repo, "lint", None).is_empty(),
        "lint still computes a key"
    );
}
