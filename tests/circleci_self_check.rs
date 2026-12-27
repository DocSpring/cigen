//! CircleCI's `setup_options: { self_check: { enabled: true } }` (#1050): the setup job checks
//! every file `cigen generate` writes, not only `.circleci/config.yml`. A commit that leaves the
//! continued `main.yml` stale (a bot bumping a file the config reads, without regenerating)
//! fails the setup job, naming the file. A check that can't run fails it too.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::circleci::log;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\ncircleci:\n  setup_options:\n    self_check: { enabled: true }\n\
    workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
    inputs: ['src/**']\n        steps:\n          - run: { name: Build, command: sh src/build.sh }\n";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/build.sh", "echo building\n")
        .generate();
    repo
}

fn run(repo: &FixtureRepo, sha: &str) -> PipelineReport {
    run_with(repo, sha, |_| {})
}

fn run_with(repo: &FixtureRepo, sha: &str, setup: impl FnOnce(&mut Simulator)) -> PipelineReport {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    setup(&mut sim);
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

#[test]
fn fresh_files_pass_the_self_check() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let report = run(&repo, &sha);
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert!(report.ran("build"), "{report}");
}

#[test]
fn a_stale_continued_config_fails_the_setup_job() {
    let repo = fixture();
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    repo.write(".circleci/main.yml", &format!("{main}# edited by hand\n"));
    let sha = repo.commit("stale main.yml");
    let report = run(&repo, &sha);
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    let log = log(&report, "setup");
    assert!(log.contains(".circleci/main.yml"), "{log}");
    assert!(!report.ran("build"), "{report}");
}

#[test]
fn a_check_that_cant_run_fails_the_setup_job() {
    let repo = fixture();
    // The generated files stay as they were, and the config they came from no longer loads.
    repo.write(".cigen/config.yml", &format!("{CONFIG}  bad: [\n"));
    let sha = repo.commit("broken config");
    let report = run(&repo, &sha);
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert!(!report.ran("build"), "{report}");
}

/// The self-check runs `cigen generate --check` in the setup job, whose checkout may be sparse
/// (`planner: { checkout: sparse }`): `.cigen/` and `.circleci/` only. Another provider's files
/// are then off the disk, marked skip-worktree, and the check reads them from git instead of
/// calling them missing. An edit to one of them in the commit still fails the check.
#[test]
fn a_sparse_checkout_checks_the_files_it_left_out_from_git() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: [github, circleci]\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Build, command: sh src/build.sh }\n",
    )
    .write("src/build.sh", "echo building\n")
    .generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    repo.commit("initial");
    // Never inherits GIT_DIR or GIT_INDEX_FILE from a git hook running these tests.
    let git = |args: &[&str]| cigen_mockci::git::run(args, repo.path()).expect("git");
    let check = || {
        support::cigen()
            .args(["generate", "--config", ".cigen", "--check"])
            .current_dir(repo.path())
            .output()
            .unwrap()
    };
    git(&["sparse-checkout", "set", ".cigen", ".circleci"]);
    assert!(!repo.path().join(".github/workflows/ci.yml").exists());
    let output = check();
    assert!(output.status.success(), "{output:?}");

    git(&["sparse-checkout", "disable"]);
    repo.write(
        ".github/workflows/ci.yml",
        &format!("{workflow}# edited by hand\n"),
    );
    repo.commit("stale workflow");
    git(&["sparse-checkout", "set", ".cigen", ".circleci"]);
    let output = check();
    assert!(!output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(".github/workflows/ci.yml"), "{stdout}");
}

const COMMITTING: &str = "self_check: { enabled: true }";

/// `commit_on_diff` commits the files `cigen generate` changed and nothing else: a file another
/// step left in the checkout stays out of the commit.
#[test]
fn commit_on_diff_commits_only_the_generated_files() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &CONFIG.replace(
            COMMITTING,
            "self_check: { enabled: true, commit_on_diff: true }",
        ),
    )
    .write("src/build.sh", "echo building\n")
    .generate();
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    repo.write(".circleci/main.yml", &format!("{main}# edited by hand\n"));
    let sha = repo.commit("stale main.yml");
    let stray = tempfile::tempdir().unwrap();
    std::fs::write(stray.path().join("token.txt"), "secret\n").unwrap();
    let report = run_with(&repo, &sha, |sim| {
        sim.provide_file("downloaded/token.txt", stray.path().join("token.txt"));
    });
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    let log = log(&report, "setup");
    let committed = log
        .split("Committed the regenerated files:")
        .nth(1)
        .unwrap_or_else(|| panic!("nothing committed: {log}"));
    assert!(committed.contains(".circleci/main.yml"), "{log}");
    assert!(!committed.contains("token.txt"), "{log}");
}

/// In a sparse setup checkout (`.cigen/` and `.circleci/`), a stale file of another provider is
/// off the disk. `generate` writes it, and the commit holds it.
#[test]
fn commit_on_diff_commits_a_generated_file_outside_a_sparse_checkout() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: [github, circleci]\ncircleci:\n  setup_options:\n    \
             self_check: {{ enabled: true, commit_on_diff: true }}\nplanner: {{ checkout: sparse }}\n{}",
            &CONFIG[CONFIG.find("workflows:").unwrap()..]
        ),
    )
    .write("src/build.sh", "echo building\n")
    .generate();
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    repo.write(
        ".github/workflows/ci.yml",
        &format!("{workflow}# edited by hand\n"),
    );
    let sha = repo.commit("stale workflow");
    let report = run(&repo, &sha);
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    let log = log(&report, "setup");
    let committed = log
        .split("Committed the regenerated files:")
        .nth(1)
        .unwrap_or_else(|| panic!("nothing committed: {log}"));
    assert!(committed.contains(".github/workflows/ci.yml"), "{log}");
}
