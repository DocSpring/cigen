//! A Docker build's context and Dockerfile are inputs cigen derives (#546): a job that builds an
//! image reruns when the Dockerfile or a file in its context changes, though its `inputs` list
//! neither, and skips when only a file outside the context changes.

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator, tests_ran};

/// A GitHub job that declares `src/**` and runs `step` (named `Run tests`), beside an image
/// directory `img` with its Dockerfile and a file the image copies.
fn fixture(step: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("image: rust:latest\ninputs: \"src/**\"\nsteps:\n  - name: Run tests\n{step}"),
        )
        .write("img/Dockerfile", "FROM alpine\nCOPY app.txt /\n")
        .write("img/app.txt", "one\n")
        .write("docker/App.Dockerfile", "FROM alpine\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "# fixture\n")
        .generate_unless_refused();
    repo
}

fn sim(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("docker/build-push-action", [])
        .provide_command("docker", "echo \"docker $*\"\n")
        .expect("a fake docker");
    sim
}

/// Whether the job ran at a commit that changes `path` to `text`, after a first run and a
/// skipped one at the commit before.
fn runs_after_changing(step: &str, path: &str, text: &str) -> bool {
    let repo = fixture(step);
    let mut sim = sim(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write(path, text);
    let changed = repo.commit("change a file");
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

const CD_AND_BUILD: &str = "    run: cd img && docker build -t app .\n";

#[test]
fn editing_the_dockerfile_reruns_a_job_that_builds_it() {
    assert!(runs_after_changing(
        CD_AND_BUILD,
        "img/Dockerfile",
        "FROM alpine:3\nCOPY app.txt /\n"
    ));
}

#[test]
fn editing_a_file_in_the_context_reruns_the_job() {
    assert!(runs_after_changing(CD_AND_BUILD, "img/app.txt", "two\n"));
}

#[test]
fn a_file_outside_the_context_still_skips() {
    let step = "    run: docker build -t app img\n";
    assert!(runs_after_changing(step, "img/app.txt", "two\n"));
    assert!(!runs_after_changing(step, "README.md", "# changed\n"));
}

#[test]
fn after_a_cd_the_context_counts_from_where_the_step_started_too() {
    // cigen looks a path up from every directory the script may be in, the start included.
    assert!(runs_after_changing(
        CD_AND_BUILD,
        "README.md",
        "# changed\n"
    ));
}

#[test]
fn a_context_of_dot_is_the_whole_project() {
    let step = "    run: docker buildx build -f docker/App.Dockerfile --push .\n";
    assert!(runs_after_changing(step, "README.md", "# changed\n"));
}

#[test]
fn a_dockerfile_named_with_its_flag_counts() {
    let step = "    run: docker build --file=docker/App.Dockerfile img\n";
    assert!(runs_after_changing(
        step,
        "docker/App.Dockerfile",
        "FROM alpine:3\n"
    ));
    assert!(!runs_after_changing(step, "README.md", "# changed\n"));
}

const ACTION: &str =
    "    uses: docker/build-push-action@v6\n    with:\n      context: img\n      push: false\n";

#[test]
fn the_build_push_actions_context_is_an_input() {
    assert!(runs_after_changing(
        ACTION,
        "img/Dockerfile",
        "FROM alpine:3\n"
    ));
    assert!(runs_after_changing(ACTION, "img/app.txt", "two\n"));
    assert!(!runs_after_changing(ACTION, "README.md", "# changed\n"));
}

#[test]
fn the_build_push_action_with_no_context_builds_the_whole_tree() {
    let step = "    uses: docker/build-push-action@v6\n";
    assert!(runs_after_changing(step, "README.md", "# changed\n"));
    let sub = "    uses: docker/build-push-action@v6\n    with:\n      context: \"{{defaultContext}}:img\"\n";
    assert!(runs_after_changing(sub, "img/app.txt", "two\n"));
    assert!(!runs_after_changing(sub, "README.md", "# changed\n"));
}

/// BuildKit reads `<Dockerfile>.dockerignore` in place of the context's `.dockerignore`, so it
/// decides what the build sees: a script's `-f` and the action's `file` both hash it.
#[test]
fn the_dockerfiles_own_ignore_file_is_an_input() {
    let script = "    run: docker build -f docker/App.Dockerfile img\n";
    let action = "    uses: docker/build-push-action@v6\n    with:\n      context: img\n      file: docker/App.Dockerfile\n";
    for step in [script, action] {
        let repo = fixture(step);
        repo.write("docker/App.Dockerfile.dockerignore", "*.md\n");
        let mut sim = sim(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        repo.write("docker/App.Dockerfile.dockerignore", "*.txt\n");
        let changed = repo.commit("change the ignore file");
        assert!(
            tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()),
            "{step}"
        );
    }
}

#[test]
fn a_build_cigen_cannot_read_always_runs() {
    for step in [
        "    run: docker buildx build --build-context assets=missing -t x img\n",
        "    run: docker buildx build --build-context=assets=https://example.com/a.git img\n",
        "    run: docker build github.com/owner/repo\n",
        "    run: docker build missing\n",
        "    run: docker buildx bake\n",
        "    uses: docker/build-push-action@v6\n    with:\n      context: img\n      build-contexts: base=missing\n",
        // GitHub matches the action and its inputs in any case (#668).
        "    uses: Docker/Build-Push-Action@v6\n    with:\n      Context: img\n      Build-Contexts: base=target:other\n",
    ] {
        let repo = fixture(step);
        // Each is refused from the config (`strict_inputs`), a context that isn't in the project
        // included: there's no workflow. Any that weren't must run every time.
        if !repo.path().join(WORKFLOW).exists() {
            continue;
        }
        let mut sim = sim(&repo);
        let first = repo.commit("initial");
        for _ in 0..2 {
            let run = sim.run(WORKFLOW, &push(&first)).unwrap();
            let job = run.job("test");
            let skipped = job
                .steps
                .iter()
                .any(|s| s.name == SKIP_STEP && job.ran(SKIP_STEP));
            assert!(job.ran(TEST_STEP) && !skipped, "{step}: {run}");
        }
    }
}
