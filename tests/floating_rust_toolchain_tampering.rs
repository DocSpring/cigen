//! The toolchain check against a step that tampers with what it reads: the toolchains file
//! rewritten for another hash on every path that records (GitHub in-job and planned, CircleCI),
//! one parallel container left on an older toolchain, and a job whose id makes its gate markers
//! share a directory with another job's toolchain copies.

mod support;

use cigen_mockci::{Outcome, Simulator};
use support::rust_planned::*;
use support::skip::{WORKFLOW, push};

/// The project with a step that writes `payload` to the toolchains file at `path` (a shell
/// word). It runs a script, since the strict reader refuses a write outside the project of content
/// it didn't see: the runtime check is what this tests.
fn overwritten(
    provider: &str,
    workflow: &str,
    path: &str,
    payload: &str,
) -> support::fixture_repo::FixtureRepo {
    let step = "          - run: { name: Overwrite, command: sh tools/overwrite.sh }\n";
    let script = format!("printf '%s' '{payload}' > {path}\n");
    project_with_files(
        provider,
        workflow,
        "",
        step,
        &[("tools/overwrite.sh", &script)],
    )
}

/// A well-formed record saying "no Rust channel", of another job's hash.
const OTHER_HASH: &str = r#"{"hash":"0","toolchains":{}}"#;
const GITHUB_FILE: &str = "\"${RUNNER_TEMP:-/tmp}/cigen-toolchains.json\"";
const CIRCLECI_FILE: &str = "\"${MOCKCI_TMP:-/tmp}/cigen/toolchains/test.json\"";

#[test]
fn github_planned_a_toolchains_file_for_another_hash_records_nothing() {
    // The dist server has moved on from what rustup installs: only an unchecked record skips.
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let repo = overwritten("github", PLANNER, GITHUB_FILE, OTHER_HASH);
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");
    assert!(planned_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(planned_ran(&second), "{second}");
}

#[test]
fn circleci_a_toolchains_file_for_another_hash_records_nothing() {
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let repo = overwritten("circleci", "", CIRCLECI_FILE, OTHER_HASH);
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");
    let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);
    assert!(circleci_ran(&run(&mut sim)));
    let second = run(&mut sim);
    assert!(circleci_ran(&second), "{second}");
}

/// The CircleCI step above writes the file the check reads: a forged record of the right hash
/// that names no channel lets a job on the older toolchain record. If the path were wrong, the
/// test above would pass for the wrong reason.
#[test]
fn circleci_the_overwritten_file_is_the_one_the_check_reads() {
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    // A script the step names, since a command substitution that expands a value is refused.
    let forge = "          - run: { name: Forge, command: sh tools/forge.sh }\n";
    let repo = project_with_files(
        "circleci",
        "",
        "",
        forge,
        &[(
            "tools/forge.sh",
            "dir=${MOCKCI_TMP:-/tmp}/cigen\n\
             printf '{\"hash\":\"%s\",\"toolchains\":{}}' \"$(cat \"$dir/hashes/test\")\" \
             > \"$dir/toolchains/test.json\"\n",
        )],
    );
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");
    let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);
    assert!(circleci_ran(&run(&mut sim)));
    let second = run(&mut sim);
    assert!(!circleci_ran(&second), "{second}");
}

const PARALLEL: &str = "        circleci:\n          parallelism: 2\n";

#[test]
fn circleci_one_parallel_container_on_an_older_toolchain_records_nothing() {
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    for node in [0, 1] {
        // Every container installs what the job hashed; then one of them goes back to the older.
        let step = format!(
            "          - run:\n              name: Older toolchain on container {node}\n              \
             command: '[ \"${{CIRCLE_NODE_INDEX:-0}}\" != {node} ] || \
             FAKE_RUSTUP_DIST=file://{} rustup update stable'\n",
            old.path().display()
        );
        let repo = project_with("circleci", "", PARALLEL, &step);
        let mut sim = simulator(&repo, new.path(), new.path());
        let sha = repo.commit("initial");
        let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);

        let first = run(&mut sim);
        assert!(circleci_ran(&first), "{first}");
        let recorder = support::circleci::log(&first, "cigen_record_test");
        assert!(recorder.contains(UNCHECKED), "container {node}\n{first}");
        let second = run(&mut sim);
        assert!(circleci_ran(&second), "container {node}\n{second}");
    }
}

#[test]
fn circleci_a_job_named_like_another_jobs_toolchain_copies_still_needs_its_own_markers() {
    // `test.toolchains` fails, so it leaves no marker, and `test`'s toolchain copies in the
    // workspace mustn't pass for one. The job is generated as `test_toolchains` (a provider's job
    // name has no `.`, `orchestrator::job_names`), so no job's marker directory can be another's
    // `<job>/toolchains`: this guards that renaming, whatever the copies' layout.
    let failing = "      test.toolchains:\n        image: cimg/base:current\n        \
                   steps:\n          - run: { name: Fail, command: exit 1 }\n";
    let repo = project_with("circleci", "", PARALLEL, failing);
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");
    let report = support::circleci::run(&mut sim, "main", &sha);
    assert_eq!(
        report.job("test_toolchains").result,
        Outcome::Failure,
        "{report}"
    );
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}

/// A parallel job's containers keep their toolchain copies inside its marker directory, so the
/// gate must count only the markers directly in it: counted recursively, container 0's copies
/// would pass for the marker of a container that failed.
#[test]
fn circleci_a_parallel_job_one_of_whose_containers_failed_fails_the_gate() {
    let fail_one = "          - run:\n              name: Fail on container 1\n              \
                    command: '[ \"${CIRCLE_NODE_INDEX:-0}\" != 1 ] || exit 1'\n";
    let repo = project_with("circleci", "", PARALLEL, fail_one);
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");
    let report = support::circleci::run(&mut sim, "main", &sha);
    assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}
