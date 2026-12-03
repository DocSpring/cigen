//! End-to-end tests of job skipping: generate a GitHub Actions workflow with cigen, run it in
//! mockci (a simulated GitHub with a real cache model), change the repository, and run it
//! again. These are the tests that would have caught the constant skip-cache key.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";
const TEST_STEP: &str = "Run tests";
const SKIP_STEP: &str = "Skip job (cached)";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nsource_file_groups:\n  app:\n    - \"src/**/*\"\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: rust:latest\nsource_files: \"@app\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n")
    .write("README.md", "# fixture\n")
    .generate();
    repo
}

/// A simulator for `repo` with the cigen binary in place, as a prebuilt image would have it.
fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.provide_file(".cigen/bin/cigen", env!("CARGO_BIN_EXE_cigen"));
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// True when the test job did its work; false when it skipped. Fails on anything else.
fn tests_ran(run: &RunReport) -> bool {
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert_ne!(job.ran(TEST_STEP), job.ran(SKIP_STEP), "{run}");
    job.ran(TEST_STEP)
}

#[test]
fn an_unchanged_tree_skips_and_a_changed_input_runs() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");

    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("src/test.sh", "echo testing more\n");
    let changed = repo.commit("change an input");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn reverting_an_input_skips_again() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let original = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&original)).unwrap()));

    repo.write("src/test.sh", "echo changed\n");
    let changed = repo.commit("change");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));

    repo.write("src/test.sh", "echo testing\n");
    let reverted = repo.commit("revert");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&reverted)).unwrap()));
}

#[test]
fn a_change_outside_the_inputs_skips() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("README.md", "# fixture, edited\n");
    let docs_only = repo.commit("edit the readme");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&docs_only)).unwrap()));
}

#[test]
fn changing_the_job_definition_runs() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: rust:latest\nsource_files: \"@app\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh --verbose\n",
    )
    .generate();
    let changed = repo.commit("change the test command");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn a_failed_job_records_no_pass_and_runs_again() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.write("src/test.sh", "echo failing; exit 1\n");
    let failing = repo.commit("break the tests");

    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&failing)).unwrap();
        let job = run.job("test");
        assert_eq!(job.result, Outcome::Failure, "{run}");
        assert!(job.ran(TEST_STEP), "{run}");
        assert!(
            job.cache_events.iter().all(|event| event.result != "saved"),
            "a failed job must not save a pass marker\n{run}"
        );
    }
}

#[test]
fn a_pass_is_forgotten_after_seven_idle_days() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    sim.advance_days(6);
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    sim.advance_days(8);
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
}

/// A pull request can use passes recorded on its base branch, but its own passes stay in the
/// pull request's scope, so a later push to main can't use them. Characterizes GitHub's cache
/// scoping, which is why a shared pass-record store is on the roadmap.
#[test]
fn pull_requests_read_main_passes_but_main_cannot_read_theirs() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let base = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&base)).unwrap()));

    repo.switch("feature", true);
    let same_inputs = repo.commit("empty change");
    let pr = |sha: &str| Event::PullRequest {
        number: 1,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.into(),
    };
    let run = sim.run(WORKFLOW, &pr(&same_inputs)).unwrap();
    assert!(!tests_ran(&run), "PR should reuse main's pass\n{run}");
    let restore = &run.job("test").cache_events[0];
    assert_eq!(restore.scope.as_deref(), Some("refs/heads/main"), "{run}");

    repo.write("src/test.sh", "echo feature\n");
    let changed = repo.commit("feature change");
    assert!(tests_ran(&sim.run(WORKFLOW, &pr(&changed)).unwrap()));

    // The same tree pushed to main can't see the pull request's pass.
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn feature_branch_pushes_do_not_trigger_the_workflow() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.switch("feature", true);
    let sha = repo.commit("initial");
    let event = Event::Push {
        branch: "feature".into(),
        sha,
    };
    assert!(!sim.run(WORKFLOW, &event).unwrap().triggered);
}

/// cigen's own generated workflows pass mockci's strict parser: no unknown keys, real runner
/// labels, valid `needs` and conditions.
#[test]
fn cigens_own_workflows_are_well_formed() {
    let dir = support::repo_root().join(".github/workflows");
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "yml") {
            cigen_mockci::workflow::load(&path).unwrap_or_else(|error| panic!("{error:#}"));
            checked += 1;
        }
    }
    assert!(
        checked >= 3,
        "expected cigen's workflows in {}",
        dir.display()
    );
}
