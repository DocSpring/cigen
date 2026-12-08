//! The shared record script (`.github/cigen/record.sh`) is what makes a pass: it writes a marker
//! file, `~/.cache/cigen/skip-cache/<job>/<hash>`, in the directory the save step saves, and the job skips
//! on a cache hit for that key. If it writes nothing, the save step saves nothing (as GitHub's
//! `actions/cache/save` does when its path doesn't exist), and the job runs again.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: rust:latest\ninputs: [\"src/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
        )
        .write("src/test.sh", "echo testing\n")
        .generate();
    repo
}

#[test]
fn the_record_script_makes_the_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&again), "{again}");
}

/// The script writes the marker for the job and hash it's given, with content: a pass is that
/// file, not just its directory.
#[test]
fn the_record_script_writes_the_jobs_marker() {
    let repo = fixture();
    let script = repo.path().join(".github/cigen/record.sh");
    let home = tempfile::tempdir().unwrap();
    // A marker an earlier run left goes: the directory holds only this run's.
    let markers = home.path().join(".cache/cigen/skip-cache/test");
    std::fs::create_dir_all(&markers).unwrap();
    std::fs::write(markers.join("old"), "left behind\n").unwrap();
    let status = std::process::Command::new("sh")
        .arg(&script)
        .arg("test")
        .env("JOB_HASH", "abc123")
        .env("HOME", home.path())
        .current_dir(repo.path())
        .status()
        .unwrap();
    assert!(status.success());
    let content = std::fs::read_to_string(markers.join("abc123")).unwrap();
    assert!(!content.trim().is_empty(), "an empty marker");
    assert!(!markers.join("old").exists());
    // Nothing goes in the checkout.
    assert!(!repo.path().join(".cigen/skip-cache").exists());

    // Without a hash it records nothing, and fails.
    let status = std::process::Command::new("sh")
        .arg(&script)
        .arg("test")
        .env_remove("JOB_HASH")
        .env("HOME", home.path())
        .current_dir(repo.path())
        .status()
        .unwrap();
    assert!(!status.success());
}

#[test]
fn a_record_script_that_writes_nothing_leaves_the_job_to_run_again() {
    let repo = fixture();
    repo.write(".github/cigen/record.sh", "true\n");
    let mut sim = simulator(&repo);
    let sha = repo.commit("a record script that records nothing");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        first
            .job("test")
            .step("Save skip cache")
            .log
            .contains(cigen_mockci::CACHE_PATH_MISSING),
        "{first}"
    );
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&again), "{again}");
}
