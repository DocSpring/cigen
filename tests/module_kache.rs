//! The kache module end to end: in mockci, the job sets kache up only when it runs, a change to
//! kache's version or config reruns it, and a kache setup that fails halfway leaves the job
//! compiling without kache rather than failing to find it. A cache never decides a skip.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const ACTION: &str = "kunobi-ninja/kache-action";
const SETUP: &str = "Set up kache";
const FALLBACK: &str = "Compile without kache";

fn job(kache: &str) -> String {
    format!(
        "modules:\n  - rust\n  - {kache}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cargo test\n"
    )
}

fn fixture(provider: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(".cigen/workflows/ci/jobs/test.yml", &job("kache"))
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

/// mockci runs steps on the host, so `rustup` is a fake, and `cargo` is one that fails the way
/// Cargo does when `RUSTC_WRAPPER` names a program that isn't there.
fn kache_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("Swatinem/rust-cache", [])
        .provide_command("rustup", "echo \"rustup $*\"\n")
        .unwrap()
        .provide_command(
            "cargo",
            "if [ -n \"${RUSTC_WRAPPER:-}\" ] && [ ! -x \"$RUSTC_WRAPPER\" ]; then\n  echo \"error: could not execute process \\`$RUSTC_WRAPPER\\`\" >&2\n  exit 101\nfi\necho \"cargo $* KACHE_ADAPTIVE_INCREMENTAL=${KACHE_ADAPTIVE_INCREMENTAL:-unset}\"\n",
        )
        .unwrap();
    sim
}

fn set_up(run: &RunReport) -> bool {
    run.job("test").ran(SETUP)
}

#[test]
fn kache_is_set_up_only_when_the_job_runs() {
    let repo = fixture("github");
    let mut sim = kache_simulator(&repo);
    sim.stub_action(ACTION, []);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first));
    assert!(set_up(&first), "{first}");
    assert!(!first.job("test").ran(FALLBACK), "{first}");
    let log = &first.job("test").step("Run tests").log;
    assert!(log.contains("KACHE_ADAPTIVE_INCREMENTAL=0"), "{first}");

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&second));
    assert!(!set_up(&second), "a skipped job sets nothing up\n{second}");
}

#[test]
fn a_change_to_kache_reruns_the_job() {
    let repo = fixture("github");
    let mut sim = kache_simulator(&repo);
    sim.stub_action(ACTION, []);
    assert!(tests_ran(
        &sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap()
    ));
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &push(&repo.commit("same"))).unwrap()
    ));

    // kache's config, which isn't in the job's `inputs`.
    repo.write(".kache.toml", "[cache]\nprefetch_enabled = false\n");
    assert!(tests_ran(
        &sim.run(WORKFLOW, &push(&repo.commit("config"))).unwrap()
    ));

    // Another kache release.
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job("kache: { version: '2.4.0' }"),
    )
    .generate();
    assert!(tests_ran(
        &sim.run(WORKFLOW, &push(&repo.commit("version"))).unwrap()
    ));
}

#[test]
fn a_kache_setup_that_fails_halfway_compiles_without_kache() {
    let repo = fixture("github");
    let mut sim = kache_simulator(&repo);
    // The action exports `RUSTC_WRAPPER` as soon as kache is unpacked, then a later step fails.
    sim.stub_failing_action(ACTION, [("RUSTC_WRAPPER", "/nonexistent/kache")]);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert_eq!(job.step(SETUP).outcome, Outcome::Failure, "{run}");
    assert!(job.ran(FALLBACK), "{run}");
    assert!(job.step("Run tests").log.contains("cargo test"), "{run}");
}

#[test]
fn the_circleci_job_tells_branches_apart_in_the_shell_not_with_pipeline_values() {
    let repo = fixture("circleci");
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml"))
        .or_else(|_| std::fs::read_to_string(repo.path().join(".circleci/config.yml")))
        .unwrap();
    assert!(text.contains("kache-v1-{{ arch }}-"), "{text}");
    assert!(!text.contains("pipeline."), "{text}");
    assert!(
        !text.contains("condition:"),
        "no conditional `when` step\n{text}"
    );
}

/// #73 never plans a CircleCI job that uses pipeline values, so a kache job that used one would
/// lose its skip. The setup workflow's `cigen plan` lists every job it plans as `--job <id>=`, and
/// isn't there at all when it plans none.
#[test]
fn the_circleci_job_that_uses_kache_is_still_planned() {
    let repo = fixture("circleci");
    let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    let planned = setup
        .lines()
        .any(|line| line.contains("cigen plan --hash-dir") && line.contains(" --job test="));
    assert!(planned, "test isn't planned\n{setup}");
}

/// What the kache action was given for `input`, from the stub's log.
fn action_input(run: &RunReport, job: &str, input: &str) -> String {
    let log = &run.job(job).step(SETUP).log;
    let prefix = format!("with.{input}: ");
    log.lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("no `{input}` input\n{run}"))
        .to_string()
}

/// `pull_request_target`, `issue_comment` and `workflow_run` run on `main`'s ref but can build a
/// pull request's code, whose `build.rs` would then write the store `main` restores. Only a
/// trigger that runs its own ref's code saves, as for pass records (#87).
#[test]
fn only_a_trusted_trigger_on_the_save_branch_saves_the_store() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci.yml",
            "github:\n  on:\n    push: {}\n    pull_request: {}\n    pull_request_target: {}\n    \
             issue_comment: { types: [created] }\n    workflow_run: {}\n",
        )
        .write(".cigen/workflows/ci/jobs/test.yml", &job("kache"))
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let sha = repo.commit("initial");
    let on = |name: &str, branch: &str| Event::OnBranch {
        name: name.into(),
        branch: branch.into(),
        sha: sha.clone(),
    };
    for (event, saves) in [
        (on("pull_request_target", "main"), "false"),
        (on("issue_comment", "main"), "false"),
        (on("workflow_run", "main"), "false"),
        (push(&sha), "true"),
        (
            Event::Push {
                branch: "feature".into(),
                sha: sha.clone(),
            },
            "false",
        ),
    ] {
        // A fresh simulator each time, so every run does the job's work.
        let mut sim = kache_simulator(&repo);
        sim.stub_action(ACTION, []);
        let run = sim.run(WORKFLOW, &event).unwrap();
        assert!(run.triggered, "{event:?}\n{run}");
        assert_eq!(action_input(&run, "test", "save-cache"), saves, "{event:?}");
    }
}

/// A cache key is written once, so jobs sharing one would keep only the first job's store.
#[test]
fn each_job_saves_its_own_store() {
    for provider in ["github", "circleci"] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
            .write(".cigen/workflows/ci/jobs/test.yml", &job("kache"))
            .write(".cigen/workflows/ci/jobs/lint.yml", &job("kache"))
            .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
            .write("Cargo.lock", "version = 4\n")
            .write("src/lib.rs", "pub fn one() {}\n")
            .generate();
        if provider == "github" {
            let mut sim = kache_simulator(&repo);
            sim.stub_action(ACTION, []);
            let sha = repo.commit("initial");
            let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
            assert_eq!(action_input(&run, "test", "cache-key-prefix"), "kache-test");
            assert_eq!(action_input(&run, "lint", "cache-key-prefix"), "kache-lint");
        } else {
            let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
            for job in ["test", "lint"] {
                let key = format!("key: kache-v1-{{{{ arch }}}}-{job}-2.5.0-{{{{ .Branch }}}}");
                assert!(text.contains(&key), "{key}\n{text}");
                let restore = format!("- kache-v1-{{{{ arch }}}}-{job}-2.5.0-main~");
                assert!(text.contains(&restore), "{restore}\n{text}");
            }
        }
    }
}
