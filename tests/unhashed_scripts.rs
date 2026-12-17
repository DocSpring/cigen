//! #622, end to end: a script a step runs that isn't a tracked file (one outside the project, or
//! a gitignored one in it) is never in the job's hash. A change to it must never leave the job
//! skipping: either cigen refuses the step, or the job runs again.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository whose `test` job runs `command`, then its tests, with only `src/**` as
/// inputs. `tools/local.sh` is gitignored, and on disk, as a developer's copy would be.
fn repo_with(command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Prepare, command: '{command}' }}\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write(".gitignore", "tools/local.sh\n")
    .write("tools/local.sh", "echo one\n")
    .write("src/test.sh", "echo testing\n");
    repo
}

#[test]
fn a_script_that_isnt_tracked_runs_the_job_again_when_it_changes_or_is_refused() {
    for (command, script) in [
        ("sh tools/local.sh", "tools/local.sh"),
        // A function runs the script where it's called.
        ("check() { sh tools/local.sh; }; check", "tools/local.sh"),
        ("bash -c \"sh tools/local.sh\"", "tools/local.sh"),
    ] {
        let repo = repo_with(command);
        if let Err(error) = repo.try_generate() {
            assert!(error.contains(support::REFUSED), "{command}\n{error}");
            continue;
        }
        // The runner gets the script from outside the commit: a cache, the image, another
        // checkout. The test puts it there after each checkout.
        let source = tempfile::tempdir().unwrap();
        let file = source.path().join("x.sh");
        std::fs::write(&file, "echo one\n").unwrap();
        let mut sim = simulator(&repo);
        sim.provide_file(script, &file);
        let sha = repo.commit("initial");
        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(first.job("test").ran(TEST_STEP), "{command}\n{first}");

        std::fs::write(&file, "echo two\n").unwrap();
        repo.write("README.md", "unrelated\n");
        let sha = repo.commit("change the script outside the commit");
        let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            second.job("test").ran(TEST_STEP),
            "{command}: the script the step runs changed, so the job must run\n{second}"
        );
    }
}

#[test]
fn a_script_the_checkout_has_still_lets_the_job_skip() {
    // Only a script the hash can't read makes the job run: a tracked one, and a tool the job
    // built in an ignored folder, still skip on an unrelated change.
    for script in [
        "sh tools/tracked.sh",
        "check() { sh tools/tracked.sh; }; check",
        "./node_modules/.bin/tool || true",
    ] {
        let repo = repo_with(script);
        repo.write("tools/tracked.sh", "echo tracked\n")
            .write(".gitignore", "tools/local.sh\nnode_modules/\n");
        if let Err(error) = repo.try_generate() {
            panic!("{script}\n{error}");
        }
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(first.job("test").ran(TEST_STEP), "{script}\n{first}");

        repo.write("README.md", "unrelated\n");
        let sha = repo.commit("an unrelated change");
        let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            !second.job("test").ran(TEST_STEP),
            "{script}: nothing the job reads changed, so it must skip\n{second}"
        );
    }
}

#[test]
fn a_script_outside_the_project_is_refused() {
    // mockci can't put a file outside the workspace, so this checks the refusal itself: under
    // `strict_inputs` a job that can't be placed is an error.
    for command in [
        "bash -e ../other/x.sh",
        "sudo sh ../other/x.sh",
        "sh ~/x.sh",
        "../other/x.sh",
    ] {
        let error = repo_with(command).try_generate().unwrap_err();
        assert!(
            error.contains("a script the step runs"),
            "{command}\n{error}"
        );
    }
}
