//! `.dockerignore` narrows a Docker build's context (#894): a file the build leaves out doesn't
//! rerun the job, a file it reads does, and the ignore file and the Dockerfile always count.
//! An ignore file cigen doesn't read fully (a `!` exception) leaves the whole context counted.
//! Only BuildKit reads the Dockerfile's own ignore file, so a build that may run on the legacy
//! builder leaves out only what the context's `.dockerignore` leaves out too.

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A GitHub job that builds `services/worker/Dockerfile` from the project's root, with an
/// ignore file beside the Dockerfile, and one that builds `img` with the context's own.
const FROM_ROOT: &str = "    run: docker buildx build -f services/worker/Dockerfile .\n";
/// The same build with plain `docker build`, which may run on the legacy builder.
const PLAIN_FROM_ROOT: &str = "    run: docker build -f services/worker/Dockerfile .\n";
const IN_IMG: &str = "    run: docker build -t app img\n";

fn fixture(step: &str, worker_ignore: &str, img_ignore: &str) -> FixtureRepo {
    fixture_with_env("", step, worker_ignore, img_ignore)
}

/// The fixture, with `env` (a job-level `env:` block, or empty) on the job.
fn fixture_with_env(env: &str, step: &str, worker_ignore: &str, img_ignore: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: rust:latest\ninputs: \"src/**\"\n{env}steps:\n  - name: Run tests\n{step}"
            ),
        )
        .write(
            "services/worker/Dockerfile",
            "FROM alpine\nCOPY services/worker /app\n",
        )
        .write("services/worker/Dockerfile.dockerignore", worker_ignore)
        .write("services/worker/main.txt", "worker\n")
        .write("services/web/main.txt", "web\n")
        .write("img/Dockerfile", "FROM alpine\nCOPY . /\n")
        .write("img/.dockerignore", img_ignore)
        .write("img/app.txt", "one\n")
        .write("img/notes.txt", "notes\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "# fixture\n")
        .generate_unless_refused();
    repo
}

fn sim(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.provide_command("docker", "echo \"docker $*\"\n")
        .expect("a fake docker");
    sim
}

/// Whether the job ran at a commit that changes `path`, after a first run and a skipped one.
fn reruns(step: &str, worker_ignore: &str, img_ignore: &str, path: &str) -> bool {
    reruns_with(step, worker_ignore, img_ignore, path, "changed\n")
}

fn reruns_with(step: &str, worker_ignore: &str, img_ignore: &str, path: &str, text: &str) -> bool {
    reruns_in(&fixture(step, worker_ignore, img_ignore), path, text)
}

/// Whether the job in `repo` ran at a commit that changes `path` to `text`, after a first run
/// and a skipped one.
fn reruns_in(repo: &FixtureRepo, path: &str, text: &str) -> bool {
    let mut sim = sim(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write(path, text);
    let changed = repo.commit("change a file");
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

/// Leaves out every file: only the Dockerfile and the ignore file count.
const ONLY_WORKER: &str = "# the worker image\n*\n";

#[test]
fn the_dockerfiles_ignore_file_narrows_a_root_context() {
    let ignore = "services/web\nimg\n*.md\n";
    assert!(reruns(FROM_ROOT, ignore, "", "services/worker/main.txt"));
    assert!(!reruns(FROM_ROOT, ignore, "", "services/web/main.txt"));
    assert!(!reruns(FROM_ROOT, ignore, "", "README.md"));
    assert!(!reruns(FROM_ROOT, ignore, "", "img/app.txt"));
}

#[test]
fn the_ignore_file_and_the_dockerfile_count_though_left_out() {
    assert!(reruns_with(
        FROM_ROOT,
        ONLY_WORKER,
        "",
        "services/worker/Dockerfile",
        "FROM alpine\nCOPY services /app\n"
    ));
    assert!(reruns(
        FROM_ROOT,
        ONLY_WORKER,
        "",
        "services/worker/Dockerfile.dockerignore"
    ));
    assert!(!reruns(
        FROM_ROOT,
        ONLY_WORKER,
        "",
        "services/worker/main.txt"
    ));
}

#[test]
fn the_contexts_own_ignore_file_narrows_it() {
    assert!(!reruns(IN_IMG, "", "notes.txt\n", "img/notes.txt"));
    assert!(reruns(IN_IMG, "", "notes.txt\n", "img/app.txt"));
    assert!(reruns(IN_IMG, "", "notes.txt\n", "img/.dockerignore"));
    // `.dockerignore` leaving itself out still counts.
    assert!(reruns(IN_IMG, "", ".dockerignore\n", "img/.dockerignore"));
}

/// With no `-f`, the build reads the context's own `Dockerfile` though its ignore file leaves
/// it out.
#[test]
fn the_default_dockerfile_counts_though_left_out() {
    // The same `FROM`, so only the file's own hash can rerun the job.
    let edited = "FROM alpine\nCOPY . /app\n";
    assert!(reruns_with(IN_IMG, "", "*\n", "img/Dockerfile", edited));
    assert!(!reruns(IN_IMG, "", "*\n", "img/app.txt"));
}

/// The Dockerfile's own ignore file is read in place of the context's: what only the context's
/// leaves out still counts.
#[test]
fn the_dockerfiles_ignore_file_wins_over_the_contexts() {
    let repo_ignore = "services/worker\n";
    let reruns_with_root_ignore = |path: &str| {
        let repo = fixture(FROM_ROOT, "img\n", "");
        repo.write(".dockerignore", repo_ignore);
        let mut sim = sim(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        repo.write(path, "changed\n");
        let changed = repo.commit("change a file");
        tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
    };
    assert!(reruns_with_root_ignore("services/worker/main.txt"));
    assert!(!reruns_with_root_ignore("img/app.txt"));
}

/// Plain `docker build` may run on the legacy builder, which reads only the context's
/// `.dockerignore`: with none, the whole context counts.
#[test]
fn plain_docker_build_counts_what_only_the_dockerfiles_file_leaves_out() {
    let own = "services/web\nimg\n*.md\n";
    assert!(reruns(PLAIN_FROM_ROOT, own, "", "README.md"));
    assert!(reruns(PLAIN_FROM_ROOT, own, "", "img/app.txt"));
}

/// With both files, plain `docker build` leaves out only what both leave out.
#[test]
fn plain_docker_build_leaves_out_what_both_files_leave_out() {
    let with_root = |path: &str| {
        let repo = fixture(PLAIN_FROM_ROOT, "img\nREADME.md\n", "");
        repo.write(".dockerignore", "img\n");
        reruns_in(&repo, path, "changed\n")
    };
    assert!(!with_root("img/app.txt"));
    assert!(with_root("README.md"));
}

/// `DOCKER_BUILDKIT=1` before the command, or in the job's `env` with no other value of it in
/// the job, makes plain `docker build` BuildKit, which reads the Dockerfile's file alone.
#[test]
fn docker_buildkit_on_narrows_plain_docker_build() {
    let inline = "    run: DOCKER_BUILDKIT=1 docker build -f services/worker/Dockerfile .\n";
    assert!(!reruns(inline, "img\n", "", "img/app.txt"));
    let on = "env:\n  DOCKER_BUILDKIT: \"1\"\n";
    let repo = fixture_with_env(on, PLAIN_FROM_ROOT, "img\n", "");
    assert!(!reruns_in(&repo, "img/app.txt", "changed\n"));
}

/// `DOCKER_BUILDKIT=0` anywhere in the job undoes the job's `env`: the legacy builder may run.
#[test]
fn docker_buildkit_off_anywhere_doesnt_narrow() {
    let on = "env:\n  DOCKER_BUILDKIT: \"1\"\n";
    let off_first = "    run: |\n      export DOCKER_BUILDKIT=0\n      docker build -f services/worker/Dockerfile .\n";
    let repo = fixture_with_env(on, off_first, "img\n", "");
    assert!(reruns_in(&repo, "img/app.txt", "changed\n"));
}

#[test]
fn an_exception_puts_back_what_it_matches() {
    let ignore = "services/web\n!services/web/keep.txt\n";
    assert!(!reruns(FROM_ROOT, ignore, "", "services/web/main.txt"));
    assert!(reruns(FROM_ROOT, ignore, "", "services/web/keep.txt"));
    assert!(reruns(FROM_ROOT, ignore, "", "README.md"));
}

#[test]
fn an_allowlist_counts_only_what_it_names() {
    let ignore = "*\n!services/web\nservices/web/tmp\n";
    assert!(reruns(FROM_ROOT, ignore, "", "services/web/main.txt"));
    assert!(!reruns(FROM_ROOT, ignore, "", "services/web/tmp/cache.txt"));
    assert!(!reruns(FROM_ROOT, ignore, "", "README.md"));
}

#[test]
fn an_exception_cigen_doesnt_read_leaves_the_whole_context_counted() {
    let ignore = "services/web\n!services/web/[ab].txt\n";
    assert!(reruns(FROM_ROOT, ignore, "", "services/web/main.txt"));
}

#[test]
fn explain_names_the_ignore_file_or_why_it_was_refused() {
    for (step, ignore, wanted) in [
        (
            FROM_ROOT,
            "img\n",
            "Docker build: context `.` narrowed by `services/worker/Dockerfile.dockerignore`",
        ),
        (
            PLAIN_FROM_ROOT,
            "img\n",
            "Docker build: context `.` hashed whole: only BuildKit reads `services/worker/Dockerfile.dockerignore`, the build may run on the legacy builder, and the context has no `.dockerignore`",
        ),
        (
            FROM_ROOT,
            "img\n!img/[ab].txt\n",
            "Docker build: context `.` hashed whole: `services/worker/Dockerfile.dockerignore` line 2, `!img/[ab].txt`: a character class, which cigen doesn't read",
        ),
    ] {
        let repo = fixture(step, ignore, "");
        repo.commit("initial");
        let output = support::cigen()
            .args(["explain", "test"])
            .current_dir(repo.path())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{output:?}");
        assert!(text.contains(wanted), "{ignore:?}: {text}");
    }
}
