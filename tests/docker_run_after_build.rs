//! #933: a trusted step that builds an image and runs it, the image named with a quoted
//! variable (`docker run "a:${H}"`). A `docker run` of a local image reads only the image and
//! the files it mounts, so cigen reads the run line: the step skips when nothing it reads
//! changes, and runs when a mounted file changes.

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A GitHub job whose one trusted step runs `script`, with `files` beside it.
fn fixture(script: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = written(
        script,
        "    trust_inputs: builds and smoke-tests the image\n",
        files,
    );
    repo.generate_unless_refused();
    repo
}

/// The project, its one step running `script` with `trust` (a `trust_inputs:` line, or empty).
fn written(script: &str, trust: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    let run: String = script
        .lines()
        .map(|line| format!("      {line}\n"))
        .collect();
    repo.write(".cigen/config.yml", "provider: github\n").write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "image: rust:latest\ninputs: \"src/**\"\nenv:\n  DOCKER_BUILDKIT: \"1\"\nsteps:\n  \
             - name: Run tests\n{trust}    shell: bash\n    run: |\n{run}"
        ),
    );
    repo.write("app/Dockerfile", "FROM alpine\nCOPY app/main.sh /\n")
        .write("app/Dockerfile.dockerignore", "*\n!app/main.sh\n")
        .write("app/main.sh", "echo main\n")
        .write("smoke/check.sh", "echo check\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "# fixture\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo
}

fn sim(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.provide_command("docker", "echo \"docker $*\"\n")
        .expect("a fake docker");
    sim
}

/// Whether the job in `repo` ran at a commit that changes `path`, after a first run and a
/// skipped one.
fn reruns(repo: &FixtureRepo, path: &str) -> bool {
    let mut sim = sim(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(
        !tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()),
        "the same commit skips"
    );
    repo.write(path, "changed\n");
    let changed = repo.commit("change a file");
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

/// `H` is set in the step, from a value cigen can't see.
const BUILD: &str = "H=\"${GITHUB_SHA}\"\ndocker build -t \"a:${H}\" -f app/Dockerfile .\n";

#[test]
fn a_build_and_run_in_one_step_skips_for_a_file_neither_reads() {
    for run in [
        "docker run \"a:${H}\"\n",
        "docker run --rm --entrypoint smoke \"a:${H}\"\n",
        "docker run --rm -v ./smoke:/smoke \"a:${H}\" /smoke/check.sh\n",
    ] {
        let repo = fixture(&format!("{BUILD}{run}"), &[]);
        assert!(!reruns(&repo, "README.md"), "{run}");
        assert!(reruns(&repo, "app/main.sh"), "{run}");
    }
}

#[test]
fn a_mounted_file_runs_the_job() {
    for run in [
        "docker run --rm -v ./smoke:/smoke \"a:${H}\" /smoke/check.sh\n",
        "docker run --rm --volume=./smoke:/smoke \"a:${H}\"\n",
    ] {
        let repo = fixture(&format!("{BUILD}{run}"), &[]);
        assert!(reruns(&repo, "smoke/check.sh"), "{run}");
        // The step was read: a file nothing reads leaves it skipping.
        assert!(!reruns(&repo, "README.md"), "{run}");
    }
}

/// A mount spelled with `$PWD`, which the strict reader refuses for any image, sets the step
/// aside: the build's `.` then makes every file count, and the job runs for a mounted file too.
#[test]
fn a_mount_the_strict_reader_refuses_still_runs_the_job() {
    let run = "docker run --rm -v \"$PWD/smoke:/smoke\" \"a:${H}\" /smoke/check.sh\n";
    let repo = fixture(&format!("{BUILD}{run}"), &[]);
    assert!(reruns(&repo, "smoke/check.sh"));
}

/// How cigen refuses a run of an image it can't see.
const UNSEEN_RUN: &str = "an image a container runs from by a reference cigen can't see";

/// Without `trust_inputs`, a run of the build's tag is read, and one after something that may
/// set the tag's variable again is refused: it may start an image cigen can't see.
#[test]
fn a_strict_step_reads_the_build_and_refuses_a_tag_set_again() {
    let run = "docker run \"a:${H}\"\n";
    let repo = written(&format!("{BUILD}{run}"), "", &[]);
    assert_eq!(repo.try_generate(), Ok(()));
    for between in [
        "H=other\n",
        "read H < smoke/check.sh\n",
        "export H=\"$1\"\n",
    ] {
        let repo = written(&format!("{BUILD}{between}{run}"), "", &[]);
        let refused = repo.try_generate().expect_err(between);
        assert!(refused.contains(UNSEEN_RUN), "{between}{refused}");
    }
    // A step that may set variables its text doesn't show (allexport) reads no unseen tag.
    let repo = written(&format!("set -a\n{BUILD}{run}"), "", &[]);
    let refused = repo.try_generate().expect_err("set -a");
    assert!(refused.contains(UNSEEN_RUN), "{refused}");
}
