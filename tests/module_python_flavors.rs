//! The `python` module's other Pythons (#783): a free-threaded build (`3.14t`), PyPy
//! (`pypy3.11`) and a version with only prereleases (`3.15`). Each floats as CPython's `3.12`
//! does: a new release it takes in moves the hash. In a cigen `matrix:` job, each instance's
//! version is its own, so a new 3.14 release moves only the `3.14t` instance. Through
//! `cigen hash`, with the release lists in local directories.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::python::*;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push};

/// The three release lists, in directories the caller holds.
struct Lists {
    python: tempfile::TempDir,
    uv: tempfile::TempDir,
    pypy: tempfile::TempDir,
}

impl Lists {
    fn new() -> Self {
        let lists = Self {
            python: tempfile::tempdir().unwrap(),
            uv: tempfile::tempdir().unwrap(),
            pypy: tempfile::tempdir().unwrap(),
        };
        lists.cpython(&["3.15.0-alpha.1", "3.14.1", "3.13.4"]);
        publish_uv(lists.uv.path(), &["0.13.13"]);
        lists.pypy_releases(&[("7.3.19", "3.11.11")]);
        lists
    }

    fn cpython(&self, versions: &[&str]) {
        publish_python(self.python.path(), versions);
    }

    fn pypy_releases(&self, releases: &[(&str, &str)]) {
        publish_pypy(self.pypy.path(), releases);
    }

    /// `cigen hash --job test` in `repo`, with `args` after it.
    fn hash(&self, repo: &FixtureRepo, args: &[&str]) -> String {
        let mut command = support::cigen();
        command
            .current_dir(repo.path())
            .args(["hash", "--job", "test"])
            .args(args)
            .env(
                "CIGEN_PYPY_VERSIONS_URL",
                format!("file://{}", self.pypy.path().display()),
            );
        for (name, value) in index_env(self.python.path(), self.uv.path()) {
            command.env(name, value);
        }
        let output = command.output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(!stderr.contains("warning"), "{stderr}");
        String::from_utf8(output.stdout).unwrap()
    }
}

/// A new release each version takes in moves its job's hash, and a release it doesn't take in
/// leaves the hash alone.
#[test]
fn each_python_floats_on_its_own_releases() {
    for (version, release, other) in [
        // A 3.14 release moves 3.14t; a 3.13 one doesn't.
        (
            "3.14t",
            ["3.14.2", "3.14.1", "3.13.4"].as_slice(),
            ["3.14.1", "3.13.5"].as_slice(),
        ),
        // A 3.15 prerelease moves 3.15, which has no stable release yet.
        (
            "3.15",
            &["3.15.0-alpha.2", "3.15.0-alpha.1", "3.14.1"],
            &["3.15.0-alpha.1", "3.14.2"],
        ),
    ] {
        let repo = fixture(&format!(": {{ version: \"{version}\" }}"));
        repo.commit("initial");
        let lists = Lists::new();
        let before = lists.hash(&repo, &[]);
        lists.cpython(other);
        assert_eq!(lists.hash(&repo, &[]), before, "{version}: {other:?}");
        lists.cpython(release);
        assert_ne!(lists.hash(&repo, &[]), before, "{version}: {release:?}");
    }

    let repo = fixture(": { version: pypy3.11 }");
    repo.commit("initial");
    let lists = Lists::new();
    let before = lists.hash(&repo, &[]);
    lists.pypy_releases(&[("7.3.19", "3.11.11"), ("7.3.20", "3.10.16")]);
    assert_eq!(lists.hash(&repo, &[]), before, "a PyPy release for 3.10");
    lists.pypy_releases(&[("7.3.20", "3.11.13"), ("7.3.19", "3.11.11")]);
    assert_ne!(lists.hash(&repo, &[]), before, "a PyPy release for 3.11");
}

/// The job: one instance per Python, with the entry's version in the module.
const MATRIX: &str = "image: ubuntu-latest
matrix:
  python: ['3.13', '3.14t', 'pypy3.11', '3.15']
inputs: ['src/**']
modules:
  - python: { cache: false, version: '${{ matrix.python }}' }
steps:
  - run: uv run pytest
";

/// Each matrix instance hashes its own Python, and a new 3.14 release moves only `3.14t`.
#[test]
fn each_matrix_instance_resolves_its_own_python() {
    let repo = files("");
    repo.write(".cigen/workflows/ci/jobs/test.yml", MATRIX)
        .generate();
    repo.commit("initial");
    let lists = Lists::new();
    let hash = |python: &str| {
        lists.hash(
            &repo,
            &["--matrix", &format!("{{\"python\":\"{python}\"}}")],
        )
    };
    let pythons = ["3.13", "3.14t", "pypy3.11", "3.15"];
    let before: Vec<String> = pythons.iter().map(|python| hash(python)).collect();
    let mut distinct = before.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), pythons.len(), "{before:?}");

    lists.cpython(&["3.15.0-alpha.1", "3.14.2", "3.14.1", "3.13.4"]);
    let after: Vec<String> = pythons.iter().map(|python| hash(python)).collect();
    for ((python, before), after) in pythons.iter().zip(&before).zip(&after) {
        assert_eq!(before != after, *python == "3.14t", "{python}");
    }
}

/// A matrix of two Pythons, as YAML in the job's `matrix:`.
fn matrix_job(pythons: &str) -> String {
    format!(
        "image: ubuntu-latest\nmatrix:\n  python: {pythons}\ninputs: ['src/**']\nmodules:\n  - python: {{ cache: false, version: '${{{{ matrix.python }}}}' }}\nsteps:\n  - run:\n      name: Run tests\n      command: uv run pytest\n"
    )
}

/// True when the instance did its work; false when it skipped.
fn ran(run: &RunReport, instance: &str) -> bool {
    let job = run.job(instance);
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert_ne!(job.ran(TEST_STEP), job.ran(SKIP_STEP), "{run}");
    job.ran(TEST_STEP)
}

/// In GitHub's run: a new 3.14 release reruns only the `3.14t` instance, and changing only an
/// entry's version in the config reruns only that entry.
#[test]
fn changing_only_a_matrix_entrys_python_reruns_that_entry() {
    let repo = files("");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &matrix_job("['3.13', '3.14t']"),
    )
    .generate();
    let mut sim = github_simulator(&repo);
    let lists = Lists::new();
    for (name, value) in index_env(lists.python.path(), lists.uv.path()) {
        sim.runner_env(name, &value);
    }
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        ran(&first, "test-3_13") && ran(&first, "test-3_14t"),
        "{first}"
    );
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        !ran(&second, "test-3_13") && !ran(&second, "test-3_14t"),
        "{second}"
    );

    lists.cpython(&["3.15.0-alpha.1", "3.14.2", "3.14.1", "3.13.4"]);
    let release = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!ran(&release, "test-3_13"), "{release}");
    assert!(
        ran(&release, "test-3_14t"),
        "a new 3.14 must rerun 3.14t\n{release}"
    );

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &matrix_job("['3.13', '3.15']"),
    )
    .generate();
    let changed = sim
        .run(WORKFLOW, &push(&repo.commit("3.14t becomes 3.15")))
        .unwrap();
    assert!(!ran(&changed, "test-3_13"), "3.13 is unchanged\n{changed}");
    assert!(ran(&changed, "test-3_15"), "{changed}");
}
