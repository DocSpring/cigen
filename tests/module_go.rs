//! The `go` module end to end on GitHub Actions, in mockci (#448): a job downloads its modules
//! only when it runs, a change to a file the module contributes reruns it, a new Go release its
//! version takes in reruns it too, and a job that narrows to `toolchains: [go]` ignores the other
//! toolchains' lockfiles. mockci caches only paths in the workspace or under `~/`, so the caches
//! (under `$RUNNER_TEMP`) are off here; `src/modules/go/tests.rs` checks their steps.

mod support;

use support::fixture_repo::FixtureRepo;
use support::go::*;
use support::skip::{WORKFLOW, push, tests_ran};

#[test]
fn github_downloads_only_when_the_job_runs() {
    let repo = fixture(": { cache: false }");
    let mut sim = github_simulator(&repo);
    let _releases = releases(&mut sim);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        first
            .job("test")
            .step(DOWNLOAD)
            .log
            .contains("go mod download"),
        "{first}"
    );

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&second), "{second}");
    assert!(
        !second.job("test").ran(DOWNLOAD),
        "a skipped job downloads nothing\n{second}"
    );
}

#[test]
fn changing_a_file_the_module_contributes_reruns_the_job() {
    // None of these is in the job's `inputs`; the go module adds them.
    for (path, contents) in [
        (
            "go.mod",
            "module example.com/demo\n\ngo 1.23\n\nrequire example.com/dep v1.0.0\n",
        ),
        ("go.sum", "example.com/dep v1.0.1 h1:def=\n"),
        ("go.work", "go 1.23\n\nuse .\n"),
        ("go.work.sum", "example.com/tool v1.0.0 h1:ghi=\n"),
        (".go-version", "1.24.1\n"),
    ] {
        let repo = fixture(": { cache: false }");
        let mut sim = github_simulator(&repo);
        let _releases = releases(&mut sim);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "changing {path} must rerun the job\n{run}");
    }
}

#[test]
fn an_unrelated_commit_keeps_the_skip() {
    let repo = fixture(": { cache: false }");
    let mut sim = github_simulator(&repo);
    let _releases = releases(&mut sim);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write("README.md", "# demo\n");
    let unrelated = repo.commit("docs");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&unrelated)).unwrap()));
}

#[test]
fn a_new_go_release_the_version_takes_in_reruns_the_job() {
    let repo = fixture(": { cache: false }");
    let mut sim = github_simulator(&repo);
    let releases = releases(&mut sim);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // Go 1.23.5 ships; `go.mod` says `go 1.23`, and nothing in the repository changes.
    publish_go(releases.path(), &["go1.24.1", "go1.23.5", "go1.23.4"]);
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "a new Go 1.23 must rerun the job\n{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // 1.24.2 and a 1.25 prerelease don't match 1.23.
    publish_go(
        releases.path(),
        &["go1.25rc1", "go1.24.2", "go1.23.5", "go1.23.4"],
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

/// A repository with Go, Rust and Node lockfiles, whose job runs Go only.
fn narrowed(extra: &str) -> FixtureRepo {
    let repo = files("");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job_with(": { cache: false }", extra),
    )
    .write("Cargo.lock", "version = 4\n")
    .write("yarn.lock", "# yarn\n")
    .write(".ruby-version", "3.4.1\n")
    .generate();
    repo
}

fn reruns_after_changing(repo: &FixtureRepo, path: &str) -> bool {
    let mut sim = github_simulator(repo);
    let _releases = releases(&mut sim);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let before = std::fs::read_to_string(repo.path().join(path)).unwrap();
    repo.write(path, &format!("{before}# changed\n"));
    let changed = repo.commit(&format!("change {path}"));
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

#[test]
fn a_job_narrowed_to_go_ignores_the_other_toolchains() {
    for path in ["Cargo.lock", "yarn.lock", ".ruby-version"] {
        assert!(
            !reruns_after_changing(&narrowed("toolchains: [go]\n"), path),
            "{path} isn't Go's"
        );
    }
    assert!(reruns_after_changing(
        &narrowed("toolchains: [go]\n"),
        "go.sum"
    ));
    assert!(reruns_after_changing(
        &narrowed("toolchains: [go]\n"),
        "go.mod"
    ));
    // Without `toolchains`, every toolchain's lockfile counts.
    assert!(reruns_after_changing(&narrowed(""), "Cargo.lock"));
}
