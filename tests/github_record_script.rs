//! The record step is what makes a pass: it writes a marker file,
//! `~/.cache/cigen/skip-cache/<job>/<hash>`, in the directory the save step saves, and the job
//! skips on a cache hit for that key. If it writes nothing, the save step saves nothing (as
//! GitHub's `actions/cache/save` does when its path doesn't exist), and the job runs again. A job
//! that checks its own pass runs the step inside cigen's skip-end action (#628).

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const END: &str = ".github/cigen/skip-end/action.yml";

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

/// skip-end's record step's script.
fn record_script(repo: &FixtureRepo) -> String {
    let text = std::fs::read_to_string(repo.path().join(END)).unwrap();
    let action: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    action["runs"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["name"].as_str() == Some("Record job completion"))
        .and_then(|step| step["run"].as_str())
        .unwrap_or_else(|| panic!("no record step in {text}"))
        .to_string()
}

/// The script writes the marker for the job and hash it's given, with content: a pass is that
/// file, not just its directory.
#[test]
fn the_record_script_writes_the_jobs_marker() {
    let repo = fixture();
    let script = record_script(&repo);
    let home = tempfile::tempdir().unwrap();
    let output = home.path().join("output");
    // A marker an earlier run left goes: the directory holds only this run's.
    let markers = home.path().join(".cache/cigen/skip-cache/test");
    std::fs::create_dir_all(&markers).unwrap();
    std::fs::write(markers.join("old"), "left behind\n").unwrap();
    let record = |hash: Option<&str>| {
        let mut command = std::process::Command::new("sh");
        command
            .args(["-c", &script])
            .env("CIGEN_JOB", "test")
            .env("CIGEN_CHECKED", "")
            .env("GITHUB_OUTPUT", &output)
            .env("HOME", home.path())
            .current_dir(repo.path());
        match hash {
            Some(hash) => command.env("JOB_HASH", hash),
            None => command.env_remove("JOB_HASH"),
        };
        command.status().unwrap()
    };
    assert!(record(Some("abc123")).success());
    let content = std::fs::read_to_string(markers.join("abc123")).unwrap();
    assert!(!content.trim().is_empty(), "an empty marker");
    assert!(!markers.join("old").exists());
    assert!(
        std::fs::read_to_string(&output)
            .unwrap()
            .contains("recorded=true")
    );
    // Nothing goes in the checkout.
    assert!(!repo.path().join(".cigen/skip-cache").exists());

    // Without a hash it records nothing, and fails.
    assert!(!record(None).success());
}

/// A record step that writes nothing (here, in a skip-end edited along with the digest the
/// workflow passes) saves nothing, and the job runs again.
#[test]
fn a_record_script_that_writes_nothing_leaves_the_job_to_run_again() {
    let repo = fixture();
    let read = |path: &str| std::fs::read_to_string(repo.path().join(path)).unwrap();
    let start = read(".github/cigen/skip-start/action.yml");
    let end = read(END);
    let script = record_script(&repo);
    let indented: String = script
        .lines()
        .map(|line| format!("        {line}\n"))
        .collect();
    assert!(end.contains(&indented), "{end}");
    let edited = end.replace(
        &indented,
        "        echo 'recorded=true' >> \"$GITHUB_OUTPUT\"\n",
    );
    std::fs::write(repo.path().join(END), &edited).unwrap();
    let workflow = read(WORKFLOW).replace(
        &cigen::skip_actions::digest(&start, &end),
        &cigen::skip_actions::digest(&start, &edited),
    );
    std::fs::write(repo.path().join(WORKFLOW), workflow).unwrap();
    let mut sim = simulator(&repo);
    let sha = repo.commit("a record step that records nothing");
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
