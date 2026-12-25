//! STATUS known problem 72: a script a step runs that git doesn't track, and doesn't ignore,
//! is placed (`steps/scripts.rs`), since the usual flow writes it, generates, then commits
//! both. These pin what happens when it's never committed. `cigen hash` walks the steps again
//! in the job's own checkout: a script absent there is unplaced, so the hash is used once and
//! the job runs, and one present but untracked is hashed from the disk. Under the planner, the
//! plan's hash must not stand for a script on another runner's disk.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

/// A `test` job with `src/**` as inputs that runs `steps` then `sh tools/new.sh` and its
/// tests, under `skip`. `tools/new.sh` is on disk, untracked and not ignored, when it's
/// generated, and left out of the commit.
fn repo(skip: &str, steps: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: {skip}\n    jobs:\n      test:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        steps:\n{steps}          \
             - run: {{ name: New, command: sh tools/new.sh }}\n            \
             continue-on-error: true\n          \
             - run: {{ name: {TEST_STEP}, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .write("tools/new.sh", "echo new\n")
    .generate_unless_refused();
    std::fs::remove_file(repo.path().join("tools/new.sh")).unwrap();
    let sha = repo.commit("initial");
    (repo, sha)
}

/// Whether the tests ran in `run`: neither the plan nor the job's own skip step skipped them.
fn tests_ran(run: &RunReport) -> bool {
    let job = run.job("test");
    job.result != Outcome::Skipped
        && job.ran(TEST_STEP)
        && !job
            .steps
            .iter()
            .any(|step| step.name == SKIP_STEP && step.outcome == Outcome::Success)
}

/// A file in the simulator's scratch space holding `text`.
fn scratch(sim: &cigen_mockci::Simulator, name: &str, text: &str) -> std::path::PathBuf {
    let path = sim.scratch_dir(name).unwrap().join("new.sh");
    std::fs::write(&path, text).unwrap();
    path
}

/// (a) Never committed and nowhere in CI's checkout: the job runs every time. The step that
/// runs it may fail (`continue-on-error`), so the job passes and records under its hash, which
/// is used once: the script is unplaced in CI's checkout.
#[test]
fn a_script_never_committed_runs_the_job_every_time() {
    let (repo, sha) = repo("in_job", "");
    let mut sim = simulator(&repo);
    for attempt in 0..3 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert_ne!(
            run.job("test")
                .steps
                .iter()
                .find(|s| s.name == SKIP_STEP)
                .map(|s| s.outcome),
            Some(Outcome::Success),
            "attempt {attempt} skipped\n{run}"
        );
    }
}

/// (b) An earlier step brings it in after the hash, from a cache or a runner's home: cigen
/// refuses the step, or the job never skips.
#[test]
fn a_script_an_earlier_step_brings_in_never_skips() {
    for restore in [
        "          - run: { name: Restore, command: 'mkdir -p tools && cp ~/new.sh tools/new.sh' }\n",
        "          - uses: actions/cache@v4\n            with: { path: tools/new.sh, key: new }\n",
    ] {
        let (repo, sha) = repo("in_job", restore);
        if !repo.path().join(WORKFLOW).is_file() {
            continue; // refused: no workflow, so nothing can skip
        }
        let mut sim = simulator(&repo);
        let home = sim.shared_home().unwrap();
        std::fs::write(home.join("new.sh"), "echo cached\n").unwrap();
        for attempt in 0..3 {
            let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
            assert!(
                run.job("test")
                    .steps
                    .iter()
                    .all(|s| s.name != SKIP_STEP || s.outcome != Outcome::Success),
                "{restore} attempt {attempt} skipped\n{run}"
            );
        }
    }
}

/// (c) On the job's disk at hash time but untracked (a self-hosted runner that doesn't clean):
/// it's hashed from the disk, so the job skips while it stays the same and reruns when it
/// changes.
#[test]
fn a_script_on_the_jobs_own_disk_is_hashed_from_it() {
    let (repo, sha) = repo("in_job", "");
    let mut sim = simulator(&repo);
    let one = scratch(&sim, "one", "echo one\n");
    sim.provide_file("tools/new.sh", &one);
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&again), "{again}");
    std::fs::write(&one, "echo two\n").unwrap();
    let changed = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&changed), "{changed}");
}

/// (d) Under the planner, the plan's runner and the job's runner each hold a copy, the same at
/// first: the job runs, then skips. A change to the job's copy alone must rerun it, whatever
/// the plan's disk holds.
#[test]
fn the_plan_never_stands_for_a_script_on_another_runners_disk() {
    let (repo, sha) = repo("planner", "");
    let mut sim = simulator(&repo);
    let plans = scratch(&sim, "plan", "echo one\n");
    let jobs = scratch(&sim, "job", "echo one\n");
    sim.provide_file_in("cigen_plan", "tools/new.sh", &plans);
    sim.provide_file_in("test", "tools/new.sh", &jobs);
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    std::fs::write(&jobs, "echo two\n").unwrap();
    let changed = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&changed),
        "the job's own copy changed (second run ran: {})\n{changed}",
        tests_ran(&again)
    );
    // The planner leaves the job to hash the file itself, and says why: no "cigen bug".
    for run in [&first, &again, &changed] {
        let log = &run.job("test").step("Compute source hash").log;
        assert!(!log.contains("cigen bug"), "{run}");
        assert!(log.contains("reads a file git doesn't track"), "{log}");
    }
}
