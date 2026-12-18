//! Before a job records its pass, `cigen check-toolchains` checks that rustup installed the
//! manifest its hash covered (known problem 31): a job that tested another toolchain, or whose
//! record of what it hashed is gone, records nothing and runs again. The dist servers are
//! `file://` directories, and `rustup` is `support::FAKE_RUSTUP`, installing from
//! `$FAKE_RUSTUP_DIST`.

mod support;

use cigen_mockci::Simulator;
use support::rust_planned::*;
use support::skip::{WORKFLOW, push};

#[test]
fn a_planned_job_that_installed_an_older_toolchain_records_nothing() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = project("github", PLANNER, "");
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(planned_ran(&first), "{first}");
    assert!(log(&first).contains(UNCHECKED), "{first}");
    assert!(
        log(&first).contains(SHA_B),
        "names the manifest it hashed\n{first}"
    );
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        planned_ran(&second),
        "a pass on an older toolchain mustn't be recorded\n{second}"
    );

    // Once rustup installs the manifest the hash covered, the job records, and then skips.
    sim.runner_env("FAKE_RUSTUP_DIST", &url(new.path()));
    let third = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(planned_ran(&third), "{third}");
    assert!(!log(&third).contains(UNCHECKED), "{third}");
    let fourth = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!planned_ran(&fourth), "{fourth}");
}

#[test]
fn an_in_job_skip_that_installed_an_older_toolchain_records_nothing() {
    let repo = project("github", "", "");
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");
    let ran = |sim: &mut Simulator| {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        (support::skip::tests_ran(&run), log(&run))
    };

    let (first, first_log) = ran(&mut sim);
    assert!(first);
    assert!(first_log.contains(UNCHECKED), "{first_log}");
    assert!(
        ran(&mut sim).0,
        "a pass on an older toolchain mustn't be recorded"
    );

    sim.runner_env("FAKE_RUSTUP_DIST", &url(new.path()));
    let (third, third_log) = ran(&mut sim);
    assert!(third);
    assert!(!third_log.contains(UNCHECKED), "{third_log}");
    assert!(!ran(&mut sim).0, "the toolchain matched, so the pass skips");
}

#[test]
fn circleci_a_job_that_installed_an_older_toolchain_records_nothing() {
    let repo = project("circleci", "", "");
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");
    let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);

    let first = run(&mut sim);
    assert!(circleci_ran(&first), "{first}");
    assert!(circleci_log(&first).contains(UNCHECKED), "{first}");
    let second = run(&mut sim);
    assert!(
        circleci_ran(&second),
        "a pass on an older toolchain mustn't be recorded\n{second}"
    );

    sim.runner_env("FAKE_RUSTUP_DIST", &url(new.path()));
    let third = run(&mut sim);
    assert!(circleci_ran(&third), "{third}");
    assert!(!circleci_log(&third).contains(UNCHECKED), "{third}");
    let fourth = run(&mut sim);
    assert!(!circleci_ran(&fourth), "{fourth}");
}

#[test]
fn a_planned_job_whose_toolchains_file_was_deleted_records_nothing() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = project_with("github", PLANNER, "", DELETES_THE_TOOLCHAINS_FILE);
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(planned_ran(&first), "{first}");
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        planned_ran(&second),
        "with no record of what it hashed, a pass mustn't be recorded\n{second}"
    );
}

#[test]
fn an_in_job_skip_whose_toolchains_file_was_deleted_records_nothing() {
    let repo = project_with("github", "", "", DELETES_THE_TOOLCHAINS_FILE);
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(support::skip::tests_ran(&first), "{first}");
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        support::skip::tests_ran(&second),
        "with no record of what it hashed, a pass mustn't be recorded\n{second}"
    );
}

#[test]
fn a_job_that_cleans_its_checkout_still_records_a_checked_pass() {
    // `git clean -xdf` removes untracked files from the checkout; the toolchains file isn't
    // there, so the job still records, and then skips.
    let repo = project_with(
        "github",
        "",
        "",
        "          - run: { name: Clean, command: rm -rf .cigen/toolchains.json }\n",
    );
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");
    assert!(support::skip::tests_ran(
        &sim.run(WORKFLOW, &push(&sha)).unwrap()
    ));
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!support::skip::tests_ran(&second), "{second}");
}

const PARALLEL: &str = "        circleci:\n          parallelism: 2\n";

/// The recorder's log, where a parallel job's toolchains are checked.
fn recorder_log(report: &cigen_mockci::PipelineReport) -> String {
    support::circleci::log(report, "cigen_record_test")
}

#[test]
fn circleci_a_parallel_job_that_installed_an_older_toolchain_records_nothing() {
    let repo = project("circleci", "", PARALLEL);
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");
    let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);

    let first = run(&mut sim);
    assert!(circleci_ran(&first), "{first}");
    assert!(recorder_log(&first).contains(UNCHECKED), "{first}");
    let second = run(&mut sim);
    assert!(
        circleci_ran(&second),
        "a pass on an older toolchain mustn't be recorded\n{second}"
    );

    sim.runner_env("FAKE_RUSTUP_DIST", &url(new.path()));
    let third = run(&mut sim);
    assert!(circleci_ran(&third), "{third}");
    assert!(!recorder_log(&third).contains(UNCHECKED), "{third}");
    let fourth = run(&mut sim);
    assert!(!circleci_ran(&fourth), "{fourth}");
}

#[test]
fn circleci_a_parallel_job_one_of_whose_containers_left_no_toolchains_records_nothing() {
    // The second container's toolchains are gone by the time it hands them to the recorder.
    // Under `strict_inputs` the `rm` of a path cigen can't see is refused: trusted, the job can
    // skip, so only the toolchain check stops the record (#626).
    let repo = project_with(
        "circleci",
        "",
        PARALLEL,
        "          - run:\n              name: Lose the toolchains on one container\n              \
         command: '[ \"${CIRCLE_NODE_INDEX:-0}\" != 1 ] || rm -rf \"$RUSTUP_HOME/update-hashes\"'\n            \
         trust_inputs: it removes only the record the toolchain check reads\n",
    );
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");
    let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);

    let first = run(&mut sim);
    assert!(circleci_ran(&first), "{first}");
    let second = run(&mut sim);
    assert!(
        circleci_ran(&second),
        "a container whose toolchains can't be checked mustn't let the job record\n{second}"
    );
}

#[test]
fn a_toolchains_file_a_step_overwrote_records_nothing() {
    // A well-formed record saying "no Rust channel", but not of this job's hash.
    let repo = project_with_files(
        "github",
        "",
        "",
        // A script, since the strict reader refuses this write as a step's own.
        "          - run: { name: Overwrite, command: sh tools/overwrite.sh }\n",
        &[(
            "tools/overwrite.sh",
            "echo '{\"hash\":\"0\",\"toolchains\":{}}' > \"${RUNNER_TEMP:-/tmp}/cigen-toolchains.json\"\n",
        )],
    );
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");
    assert!(support::skip::tests_ran(
        &sim.run(WORKFLOW, &push(&sha)).unwrap()
    ));
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        support::skip::tests_ran(&second),
        "an overwritten record mustn't let the job record\n{second}"
    );
}
