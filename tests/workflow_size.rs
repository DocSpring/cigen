//! GitHub refuses a workflow file over 500 KB. Every job that checks its inputs installs cigen,
//! and the install script inlined in each of them once took a real repository's workflow to
//! 963 KB. Jobs share `.github/cigen/install.sh` instead, which `cigen generate` writes and
//! rewrites, so 200 jobs stay well under the limit.

mod support;

use support::fixture_repo::FixtureRepo;

const JOBS: usize = 200;
const GITHUB_LIMIT: usize = 500 * 1024;

fn repo(jobs: usize) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n");
    for index in 0..jobs {
        repo.write(
            &format!(".cigen/workflows/ci/jobs/test_{index:03}.yml"),
            &format!(
                "inputs: [\"src/part_{index:03}/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: make test PART={index:03}\n"
            ),
        );
    }
    repo.generate();
    repo
}

#[test]
fn two_hundred_jobs_stay_well_under_githubs_workflow_size_limit() {
    let repo = repo(JOBS);
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    // About 2.4 KB a job (486 KB); with the scripts inlined it was about 5.3 KB (1,067 KB).
    assert!(
        workflow.len() < GITHUB_LIMIT,
        "{} bytes for {JOBS} jobs",
        workflow.len()
    );
    assert_eq!(
        workflow
            .matches("sh \"$GITHUB_WORKSPACE/.github/cigen/install.sh\"")
            .count(),
        JOBS
    );
    assert!(!workflow.contains("sha256sum"), "no job inlines the script");
}

/// The script is generated: a hand edit is overwritten by the next `cigen generate`, and a
/// config with no job that installs cigen gets no script.
#[test]
fn generate_writes_the_script_only_when_a_job_runs_it_and_rewrites_it() {
    let repo = repo(1);
    let path = repo.path().join(".github/cigen/install.sh");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("sha256sum"), "{written}");
    std::fs::write(&path, "echo trust me\n").unwrap();
    repo.generate();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), written);

    let plain = FixtureRepo::new();
    plain
        .write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "steps:\n  - run:\n      name: Run tests\n      command: make test\n",
        )
        .generate();
    assert!(!plain.path().join(".github/cigen").exists());
}
