//! A floating Rust channel resolved once per pipeline, in the plan (known problem 31): the plan
//! hands each job the manifest it hashed (`CIGEN_RUST_CHANNELS`), so a job that can't reach the
//! dist server still hashes what its plan did and can skip. And before a job records its pass,
//! `cigen check-toolchains` checks that rustup installed the manifest its hash covered: a job
//! that tested an older toolchain records nothing and runs again. The dist servers are
//! `file://` directories, and `rustup` is `support::FAKE_RUSTUP`, which installs from
//! `$FAKE_RUSTUP_DIST` when a test sets it.

mod support;

use cigen_mockci::{Outcome, PipelineReport, RunReport, Simulator};
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push};

const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const TESTS: &str = "Run tests";
const UNCHECKED: &str = "cigen check-toolchains::Rust `stable`";

/// A dist server whose `stable` checksum is `sha`.
fn dist(sha: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    publish(dir.path(), sha);
    dir
}

fn publish(dist: &Path, sha: &str) {
    std::fs::create_dir_all(dist.join("dist")).unwrap();
    std::fs::write(
        dist.join("dist/channel-rust-stable.toml.sha256"),
        format!("{sha}  channel-rust-stable.toml\n"),
    )
    .unwrap();
}

fn url(dist: &Path) -> String {
    format!("file://{}", dist.display())
}

/// A rust job; `extra` is more of its config (indented as a job's keys), `workflow` the
/// workflow's own keys.
fn project(provider: &str, workflow: &str, extra: &str) -> FixtureRepo {
    let image = if provider == "circleci" {
        "cimg/base:current"
    } else {
        "ubuntu-latest"
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: {provider}\nworkflows:\n  ci:\n{workflow}    jobs:\n      test:\n        \
             image: {image}\n        inputs: ['src/**']\n        modules: [rust]\n{extra}        \
             steps:\n          - run: {{ name: {TESTS}, command: cargo test }}\n"
        ),
    )
    .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
    .write("rust-toolchain.toml", "[toolchain]\nchannel = \"stable\"\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

/// The simulator, resolving `stable` from `hashed` and installing it from `installed`.
fn simulator(repo: &FixtureRepo, hashed: &Path, installed: &Path) -> Simulator {
    let mut sim = support::skip::simulator(repo);
    sim.runner_env("CIGEN_RUST_DIST_URL", &url(hashed))
        .runner_env("FAKE_RUSTUP_DIST", &url(installed))
        .stub_action("Swatinem/rust-cache", [])
        .provide_command("rustup", support::FAKE_RUSTUP)
        .unwrap()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    sim
}

/// The job's logs, joined.
fn log(run: &RunReport) -> String {
    run.job("test")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

/// Whether the test job did its work in a planned run (the plan skips it otherwise), with
/// the run green and the job's hash the plan's.
fn planned_ran(run: &RunReport) -> bool {
    support::planner::green(run);
    let job = run.job("test");
    match job.result {
        Outcome::Success => {
            assert!(job.ran(TESTS), "{run}");
            true
        }
        Outcome::Skipped => {
            assert!(job.steps.is_empty(), "{run}");
            false
        }
        other => panic!("test ended {other:?}\n{run}"),
    }
}

const PLANNER: &str = "    skip: planner\n";

#[test]
fn a_planned_job_that_cant_reach_the_dist_server_hashes_its_plans_manifest() {
    // The job's own environment points `cigen hash` at a dist server that isn't there; the
    // plan job's doesn't.
    let repo = project(
        "github",
        PLANNER,
        "        env:\n          CIGEN_RUST_DIST_URL: file:///nonexistent/rust-dist\n",
    );
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(planned_ran(&first), "{first}");
    assert!(
        !log(&first).contains("couldn't be resolved"),
        "the job must not fetch the channel\n{first}"
    );
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        !planned_ran(&second),
        "the plan's manifest passed: skip\n{second}"
    );

    publish(server.path(), SHA_B);
    let third = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        planned_ran(&third),
        "a new stable must rerun the job\n{third}"
    );
}

#[test]
fn a_planned_job_that_installed_an_older_toolchain_records_nothing() {
    let repo = project("github", PLANNER, "");
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(planned_ran(&first), "{first}");
    assert!(log(&first).contains(UNCHECKED), "{first}");
    assert!(
        log(&first).contains(SHA_B),
        "names the manifest it hashed\n{first}"
    );
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        planned_ran(&second),
        "a pass on an older toolchain mustn't be recorded\n{second}"
    );

    // Once rustup installs the manifest the hash covered, the job records, and then skips.
    sim.runner_env("FAKE_RUSTUP_DIST", &url(new.path()));
    let third = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(planned_ran(&third), "{third}");
    assert!(!log(&third).contains(UNCHECKED), "{third}");
    let fourth = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!planned_ran(&fourth), "{fourth}");
}

#[test]
fn an_in_job_skip_that_installed_an_older_toolchain_records_nothing() {
    let repo = project("github", "", "");
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");
    let ran = |sim: &mut Simulator| {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        (support::skip::tests_ran(&run), log(&run))
    };

    let (first, first_log) = ran(&mut sim);
    assert!(first);
    assert!(first_log.contains(UNCHECKED), "{first_log}");
    assert!(
        ran(&mut sim).0,
        "a pass on an older toolchain mustn't be recorded"
    );

    sim.runner_env("FAKE_RUSTUP_DIST", &url(new.path()));
    let (third, third_log) = ran(&mut sim);
    assert!(third);
    assert!(!third_log.contains(UNCHECKED), "{third_log}");
    assert!(!ran(&mut sim).0, "the toolchain matched, so the pass skips");
}

/// Whether the test job ran in a CircleCI pipeline (the plan leaves it out otherwise).
fn circleci_ran(report: &PipelineReport) -> bool {
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report.ran("test")
}

fn circleci_log(report: &PipelineReport) -> String {
    support::circleci::log(report, "test")
}

#[test]
fn circleci_a_job_that_installed_an_older_toolchain_records_nothing() {
    let repo = project("circleci", "", "");
    let (new, old) = (dist(SHA_B), dist(SHA_A));
    let mut sim = simulator(&repo, new.path(), old.path());
    let sha = repo.commit("initial");
    let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);

    let first = run(&mut sim);
    assert!(circleci_ran(&first), "{first}");
    assert!(circleci_log(&first).contains(UNCHECKED), "{first}");
    let second = run(&mut sim);
    assert!(
        circleci_ran(&second),
        "a pass on an older toolchain mustn't be recorded\n{second}"
    );

    sim.runner_env("FAKE_RUSTUP_DIST", &url(new.path()));
    let third = run(&mut sim);
    assert!(circleci_ran(&third), "{third}");
    assert!(!circleci_log(&third).contains(UNCHECKED), "{third}");
    let fourth = run(&mut sim);
    assert!(!circleci_ran(&fourth), "{fourth}");
}

#[test]
fn circleci_a_job_that_cant_reach_the_dist_server_hashes_its_plans_manifest() {
    let repo = project(
        "circleci",
        "",
        "        env:\n          CIGEN_RUST_DIST_URL: file:///nonexistent/rust-dist\n",
    );
    let server = dist(SHA_A);
    let mut sim = simulator(&repo, server.path(), server.path());
    let sha = repo.commit("initial");
    let run = |sim: &mut Simulator| support::circleci::run(sim, "main", &sha);

    let first = run(&mut sim);
    assert!(circleci_ran(&first), "{first}");
    assert!(
        !circleci_log(&first).contains("couldn't be resolved"),
        "the job must not fetch the channel\n{first}"
    );
    assert!(
        !circleci_ran(&run(&mut sim)),
        "the plan's manifest passed: skip"
    );

    publish(server.path(), SHA_B);
    assert!(
        circleci_ran(&run(&mut sim)),
        "a new stable must rerun the job"
    );
}
