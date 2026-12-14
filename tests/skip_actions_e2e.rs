//! cigen's skip actions (`.github/cigen/skip-start` and `skip-end`, #628) end to end in mockci:
//! a missing or stale action fails the job, never skips it; an action edited along with the
//! digest the workflow passes moves the job's hash, so the job runs; an edited `install.sh`, or a
//! `skip-start` edited to drop its digest check, fails a job that would skip; a scheduled run never skips;
//! and a job's own steps with `if: failure()` or `if: always()` run as they did with the inline
//! steps.

mod support;

use cigen_mockci::{Event, Outcome};
use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator, tests_ran};

/// A file's SHA-256, as the job's check of cigen's files lists it.
fn sha256_hex(text: &str) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(text.as_bytes()))
}

const START: &str = ".github/cigen/skip-start/action.yml";
const END: &str = ".github/cigen/skip-end/action.yml";
const INSTALL: &str = ".github/cigen/install.sh";

fn fixture(steps: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("image: ubuntu-latest\ninputs: [\"src/**\"]\nsteps:\n{steps}"),
        )
        .write("src/test.sh", "echo testing\n")
        .generate();
    repo
}

const TESTS: &str = "  - run:\n      name: Run tests\n      command: sh src/test.sh\n";

/// The job failed: its steps didn't run and it recorded nothing, so it didn't skip either.
fn failed(run: &cigen_mockci::RunReport) -> bool {
    let job = run.job("test");
    let skipped = (job.steps.iter())
        .any(|step| step.name == "Skip job (cached)" && step.outcome != Outcome::Skipped);
    job.result == Outcome::Failure && !job.ran(TEST_STEP) && !skipped
}

#[test]
fn a_job_skips_on_its_pass_through_the_actions() {
    let repo = fixture(TESTS);
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(
        workflow.contains("uses: ./.github/cigen/skip-start\n"),
        "{workflow}"
    );
    assert!(!workflow.contains("Compute source hash"), "{workflow}");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&again));
    assert!(!again.job("test").ran("Record job completion"), "{again}");
}

/// A scheduled run never skips, as with the inline steps: it exists to run unchanged code again.
/// It still records its pass, so the next push skips.
#[test]
fn a_scheduled_run_never_skips_through_the_actions() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    github:\n      on:\n        \
         push: { branches: [main] }\n        schedule: [{ cron: '0 3 * * *' }]\n    jobs:\n      \
         test:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        \
         steps:\n          - run: { name: Run tests, command: sh src/test.sh }\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    let nightly = Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.clone(),
    };
    let scheduled = sim.run(WORKFLOW, &nightly).unwrap();
    assert!(tests_ran(&scheduled), "{scheduled}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

/// Without either action the job fails: `skip-start` can't be found, or its hash step finds
/// `skip-end` missing.
#[test]
fn a_missing_action_fails_the_job() {
    for missing in [START, END] {
        let repo = fixture(TESTS);
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
        std::fs::remove_file(repo.path().join(missing)).unwrap();
        let sha = repo.commit("lose an action");
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(failed(&run), "{missing}\n{run}");
    }
}

/// An action that isn't the one the workflow was generated with (an older cigen's, or a hand
/// edit) fails the job before it can skip on the pass it recorded: `skip-start` at the job's check
/// of cigen's files, and `skip-end` at `skip-start`'s hash step, which compares both actions with
/// the digest the workflow passes. With the check's line for `skip-start` edited to match, the
/// hash step still refuses it.
#[test]
fn a_stale_action_fails_the_job() {
    for stale in [START, END] {
        let repo = fixture(TESTS);
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
        let path = repo.path().join(stale);
        let text = std::fs::read_to_string(&path).unwrap();
        let older = text
            .replace("Job cache hit", "Pass found")
            .replace("description: The job's hash", "description: Its hash");
        assert_ne!(older, text);
        std::fs::write(&path, &older).unwrap();
        let sha = repo.commit("an older action");
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(failed(&run), "{stale}\n{run}");
        if stale == START {
            let check = &run.job("test").step("Check cigen's files").log;
            assert!(check.contains(&format!("{START}: FAILED")), "{run}");
            let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
            let matched = workflow.replace(&sha256_hex(&text), &sha256_hex(&older));
            assert_ne!(matched, workflow);
            std::fs::write(repo.path().join(WORKFLOW), matched).unwrap();
            let sha = repo.commit("an older action, past the check");
            let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
            assert!(failed(&run), "{stale}\n{run}");
            let log = &run.job("test").step("Compute source hash").log;
            assert!(
                log.contains("aren't the ones this workflow was generated with"),
                "{log}"
            );
            continue;
        }
        let log = &run.job("test").step("Compute source hash").log;
        assert!(
            log.contains("aren't the ones this workflow was generated with"),
            "{log}"
        );
    }
}

/// The actions' files go into the hash: edited along with the digest the workflow passes and the
/// job's check of cigen's files (as a project that changes them deliberately would), the job's
/// hash moves and it runs rather than skip on the pass the unedited actions recorded.
#[test]
fn an_edited_action_moves_the_hash() {
    let repo = fixture(TESTS);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    let read = |path: &str| std::fs::read_to_string(repo.path().join(path)).unwrap();
    let (start, end) = (read(START), read(END));
    let before = cigen::skip_actions::digest(&start, &end);
    let edited = start.replace("Job cache hit", "Pass found");
    assert_ne!(edited, start);
    let after = cigen::skip_actions::digest(&edited, &end);
    std::fs::write(repo.path().join(START), &edited).unwrap();
    let workflow = read(WORKFLOW);
    assert!(workflow.contains(&before), "{workflow}");
    std::fs::write(
        repo.path().join(WORKFLOW),
        workflow
            .replace(&before, &after)
            .replace(&sha256_hex(&start), &sha256_hex(&edited)),
    )
    .unwrap();
    let sha = repo.commit("edit the action and its digest");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    // Its own pass is recorded under the new hash.
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

/// `skip-start` checks `install.sh`'s SHA-256 before it runs it: the cigen the script installs
/// computes the hash and decides the skip, and the job's hash covers the version the step passes,
/// never the script. A run that would skip on its recorded pass, with only `install.sh` edited,
/// fails instead, and runs nothing.
#[test]
fn a_hand_edited_install_script_fails_a_job_that_would_skip() {
    let repo = fixture(TESTS);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    let path = repo.path().join(INSTALL);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{text}echo modified locally\n")).unwrap();
    let sha = repo.commit("edit install.sh");
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(failed(&run), "{run}");
        let install = &run.job("test").step("Install cigen").log;
        assert!(install.contains(&format!("{INSTALL}: FAILED")), "{run}");
        assert!(!install.contains("modified locally"), "{run}");
    }
}

/// `skip-start` compares both skip actions with the digest the workflow passes only from its own
/// text, so the job's check of cigen's files covers it: edited by hand to drop that comparison
/// (and so able to skip on a stale `skip-end`), it fails the job, run after run, and never skips.
#[test]
fn a_skip_start_edited_to_drop_its_digest_check_never_skips() {
    let repo = fixture(TESTS);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    let path = repo.path().join(START);
    let text = std::fs::read_to_string(&path).unwrap();
    let edited = text.replace(r#" --skip-actions \"\$CIGEN_DIGEST\""#, "");
    assert_ne!(edited, text);
    std::fs::write(&path, edited).unwrap();
    let sha = repo.commit("drop the digest check");
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(failed(&run), "{run}");
        let check = &run.job("test").step("Check cigen's files").log;
        assert!(check.contains(&format!("{START}: FAILED")), "{run}");
    }
}

const GUARDED: &str = "  - run:\n      name: Run tests\n      command: sh src/test.sh\n  \
     - run:\n      name: On failure\n      command: echo failed\n      if: failure()\n  \
     - run:\n      name: Always\n      command: echo always\n      if: always()\n";

/// `if: failure()` and `if: always()` steps run as they did with the inline steps: both under
/// the skip condition, so neither runs on a skip; a failing step leaves no pass; and a
/// `skip-start` that fails (no `run` output) lets them run, as a failed inline hash step did.
#[test]
fn failure_and_always_steps_behave_as_before() {
    let repo = fixture(GUARDED);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = first.job("test");
    assert!(
        job.ran(TEST_STEP) && !job.ran("On failure") && job.ran("Always"),
        "{first}"
    );

    let skipped = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = skipped.job("test");
    assert_eq!(job.result, Outcome::Success, "{skipped}");
    assert!(job.ran("Skip job (cached)"), "{skipped}");
    assert!(
        !job.ran(TEST_STEP) && !job.ran("On failure") && !job.ran("Always"),
        "{skipped}"
    );

    // A failing step: the failure step runs, and nothing is recorded, so it runs again.
    repo.write("src/test.sh", "exit 1\n");
    let sha = repo.commit("break the tests");
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        let job = run.job("test");
        assert_eq!(job.result, Outcome::Failure, "{run}");
        assert!(
            job.ran(TEST_STEP) && job.ran("On failure") && job.ran("Always"),
            "{run}"
        );
        assert!(!job.ran("Record job completion"), "{run}");
    }

    // `skip-start` itself fails.
    std::fs::remove_file(repo.path().join(END)).unwrap();
    let sha = repo.commit("lose skip-end");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Failure, "{run}");
    assert!(
        !job.ran(TEST_STEP) && job.ran("On failure") && job.ran("Always"),
        "{run}"
    );
}
