//! A trusted step that sources a script before a `docker build`. The sourced script may change
//! what the build reads: it may `cd` so the context is another folder, export
//! `DOCKER_BUILDKIT=0` so the Dockerfile's own ignore file isn't read, or define a `docker`
//! function that builds something else. cigen doesn't read the script, so a change to what the
//! real build reads must still rerun the job.

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A GitHub job whose one step runs `script`, trusted, with `env` (a job-level `env:` block, or
/// empty) on the job and `files` written beside it.
fn fixture(env: &str, script: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    let run: String = script
        .lines()
        .map(|line| format!("      {line}\n"))
        .collect();
    repo.write(".cigen/config.yml", "provider: github\n").write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "image: rust:latest\ninputs: \"src/**\"\n{env}steps:\n  - name: Run tests\n    \
             trust_inputs: sets the image's versions\n    shell: bash\n    run: |\n{run}"
        ),
    );
    repo.write("img/Dockerfile", "FROM alpine\nCOPY . /\n")
        .write("img/app.txt", "app\n")
        .write("img/notes.txt", "notes\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "# fixture\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.generate_unless_refused();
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
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write(path, "changed\n");
    let changed = repo.commit("change a file");
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

const BUILDKIT: &str = "env:\n  DOCKER_BUILDKIT: \"1\"\n";

/// Without a sourced script, the build's ignore file leaves `img/notes.txt` out, so changing it
/// doesn't rerun the job. The cases below would skip the same way if cigen narrowed them.
#[test]
fn without_a_sourced_script_the_ignore_file_narrows_the_build() {
    let repo = fixture(
        BUILDKIT,
        "docker build -f img/Dockerfile img\n",
        &[("img/Dockerfile.dockerignore", "notes.txt\n")],
    );
    assert!(!reruns(&repo, "img/notes.txt"));
}

/// The sourced script moves the shell, so the build's context is `deploy/img`.
#[test]
fn a_sourced_script_that_moves_the_shell_reruns_for_the_real_context() {
    let repo = fixture(
        BUILDKIT,
        "source scripts/env.sh\ndocker build -t app img\n",
        &[
            ("scripts/env.sh", "cd deploy\n"),
            ("img/.dockerignore", "*\n"),
            ("deploy/img/Dockerfile", "FROM alpine\nCOPY . /\n"),
            ("deploy/img/app.txt", "app\n"),
        ],
    );
    assert!(reruns(&repo, "deploy/img/app.txt"));
}

/// The sourced script turns BuildKit off, so the legacy builder reads only the context's own
/// `.dockerignore`, which leaves `notes.txt` in.
#[test]
fn a_sourced_script_that_turns_buildkit_off_reruns_for_what_the_legacy_builder_reads() {
    let repo = fixture(
        BUILDKIT,
        "source scripts/env.sh\ndocker build -f img/Dockerfile img\n",
        &[
            ("scripts/env.sh", "export DOCKER_BUILDKIT=0\n"),
            ("img/Dockerfile.dockerignore", "notes.txt\n"),
        ],
    );
    assert!(reruns(&repo, "img/notes.txt"));
}

/// The sourced script defines a `docker` function that builds `other`, not `img`.
#[test]
fn a_sourced_docker_function_reruns_for_what_it_builds() {
    let repo = fixture(
        BUILDKIT,
        "source scripts/env.sh\ndocker build -t app img\n",
        &[
            (
                "scripts/env.sh",
                "docker() { command docker build -t app other; }\n",
            ),
            ("img/.dockerignore", "*\n"),
            ("other/Dockerfile", "FROM alpine\nCOPY . /\n"),
            ("other/app.txt", "app\n"),
        ],
    );
    assert!(reruns(&repo, "other/app.txt"));
}

const VERSIONS: &str = "# pins\nexport NODE_VERSION=22.11.0\nexport APP_RELEASE=\"2026.12\"\n";

/// Whether the job in `repo` ran at a commit that writes `text` to `path`, after a first run
/// and a skipped one.
fn reruns_with(repo: &FixtureRepo, path: &str, text: &str) -> bool {
    let mut sim = sim(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write(path, text);
    let changed = repo.commit("change a file");
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

/// A sourced script of literal exports is read (#904): the build narrows as if the step didn't
/// source it, so neither a file the ignore file leaves out nor one outside the build reruns it.
#[test]
fn a_sourced_script_of_literal_exports_narrows_the_build() {
    let files = [
        ("scripts/versions.sh", VERSIONS),
        ("img/Dockerfile.dockerignore", "notes.txt\n"),
    ];
    let script = "source scripts/versions.sh\ndocker build -f img/Dockerfile img\n";
    assert!(!reruns(&fixture(BUILDKIT, script, &files), "img/notes.txt"));
    assert!(!reruns(&fixture(BUILDKIT, script, &files), "README.md"));
    assert!(reruns(&fixture(BUILDKIT, script, &files), "img/app.txt"));
}

/// The sourced script is an input: a new pin in it reruns the job, still read in full.
#[test]
fn editing_a_sourced_script_of_literal_exports_reruns_the_job() {
    let repo = fixture(
        BUILDKIT,
        ". ./scripts/versions.sh\ndocker build -f img/Dockerfile img\n",
        &[
            ("scripts/versions.sh", VERSIONS),
            ("img/Dockerfile.dockerignore", "notes.txt\n"),
        ],
    );
    assert!(reruns_with(
        &repo,
        "scripts/versions.sh",
        "export NODE_VERSION=23.0.0\n"
    ));
}
