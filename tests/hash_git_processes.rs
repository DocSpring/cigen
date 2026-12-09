//! Hashing reads each repository's listing once (`pathspec::Snapshot`), for the config and every
//! job, so the git processes it starts don't grow with the paths it asks about. The planner's
//! `--github-hashes` once asked `git rev-parse --show-toplevel` again for every path its config
//! check and its modules looked at, which made it several seconds slower on a real repository.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

/// How many scripts the job's steps name: each is a path hashing asks git about.
const SCRIPTS: usize = 12;

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    let steps: String = (0..SCRIPTS)
        .map(|n| format!("  - run: sh scripts/step{n}.sh\n"))
        .collect();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("inputs: \"src/**\"\nsteps:\n{steps}"),
        )
        .write(
            ".cigen/workflows/ci/jobs/lint.yml",
            &format!("inputs: \"src/**\"\nsteps:\n{steps}"),
        )
        .write("src/lib.txt", "one\n");
    for n in 0..SCRIPTS {
        repo.write(&format!("scripts/step{n}.sh"), &format!("echo {n}\n"));
    }
    repo.commit("initial");
    repo
}

/// Runs cigen with `args` in `dir`, and counts the git processes it started.
fn git_processes(dir: &Path, args: &[&str]) -> usize {
    let trace = tempfile::NamedTempFile::new().unwrap();
    let output_file = tempfile::NamedTempFile::new().unwrap();
    let output = support::cigen()
        .current_dir(dir)
        .args(args)
        .env("GIT_TRACE", trace.path())
        .env("GITHUB_OUTPUT", output_file.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    std::fs::read_to_string(trace.path())
        .unwrap()
        .lines()
        .filter(|line| line.contains("trace: built-in: git "))
        .count()
}

/// The planner's `--github-hashes` with `jobs` (`<name>:<job>`).
fn plan(dir: &Path, jobs: &[&str]) -> usize {
    let mut args = vec!["plan", "--github-hashes"];
    for job in jobs {
        args.extend(["--github-job", job]);
    }
    git_processes(dir, &args)
}

/// Before, every job asked git again what the first had: 19 git processes for one job, 28 for
/// two that read the same files.
#[test]
fn a_second_job_reading_the_same_files_starts_no_more_git() {
    let repo = repo();
    let one = plan(repo.path(), &["test:test"]);
    let two = plan(repo.path(), &["test:test", "lint:lint"]);
    assert_eq!(one, two, "git processes for one job, then two");
}

/// `cigen hash --job` reads the listings once for the config and the job, as the planner does.
/// Before #501 neither held a snapshot, so both started 19 git processes and this passed: it
/// guards `job_hash`'s snapshot, whose removal alone makes it fail (19 against the planner's 15).
#[test]
fn hashing_one_job_starts_as_much_git_as_the_planner_does_for_it() {
    let repo = repo();
    let alone = git_processes(repo.path(), &["hash", "--job", "test"]);
    assert!(
        alone <= plan(repo.path(), &["test:test"]),
        "{alone} git processes for `cigen hash --job test`"
    );
}
