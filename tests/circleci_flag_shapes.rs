//! Flag-gated jobs of every shape on CircleCI, end to end in mockci: a matrix job, a parallel
//! job, two gated jobs joined by `needs`, a workflow whose only job is gated, and a flag with
//! `forks: true`. Each is left out without its flag and runs with it. Adding `run_if_flag` to a
//! job changes its hash once.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const BUILD: &str = "      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: echo build
";

fn fixture(flags: &str, jobs: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: circleci\nflags:\n{flags}workflows:\n  ci:\n    jobs:\n{BUILD}{jobs}"),
    )
    .write("src/main.sh", "echo main\n")
    .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    // Every stand-in, the registry's included: a live lookup of `cimg/base:current` could
    // time out under load, or the tag move, between two pipelines (#459).
    support::skip::simulator(repo)
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// Runs a push and checks the setup job and every gate passed.
fn pipeline(sim: &mut Simulator, event: &Event) -> PipelineReport {
    let report = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    for run in report.workflows.values() {
        for (name, job) in &run.jobs {
            if name.starts_with("cigen_gate") {
                assert_eq!(job.result, Outcome::Success, "{name}: {report}");
            }
        }
    }
    report
}

/// Runs `jobs` (gated by `extra`) on a plain commit, then on one with `[extra]`, and checks
/// `gated` ran only the second time.
fn left_out_then_run(jobs: &str, gated: &[&str]) {
    let repo = fixture("  extra: { subject: '[extra]' }\n", jobs);
    let mut sim = simulator(&repo);
    let plain = pipeline(&mut sim, &push(&repo.commit("A plain commit")));
    assert!(plain.ran("build"), "{plain}");
    for job in gated {
        assert!(!plain.ran(job), "{job}\n{plain}");
    }
    let flagged = pipeline(&mut sim, &push(&repo.commit("More [extra]")));
    for job in gated {
        assert!(flagged.ran(job), "{job}\n{flagged}");
    }
}

#[test]
fn a_gated_matrix_job() {
    left_out_then_run(
        "      extra:\n        image: cimg/base:current\n        run_if_flag: extra\n        \
         matrix:\n          arch: [amd64, arm64]\n        steps:\n          - run: echo ${{ matrix.arch }}\n",
        &["extra-amd64", "extra-arm64"],
    );
}

#[test]
fn a_gated_parallel_job() {
    left_out_then_run(
        "      extra:\n        image: cimg/base:current\n        run_if_flag: extra\n        \
         circleci:\n          parallelism: 2\n        steps:\n          - run: echo $CIRCLE_NODE_INDEX\n",
        &["extra"],
    );
}

#[test]
fn two_gated_jobs_joined_by_needs() {
    left_out_then_run(
        "      extra_a:\n        image: cimg/base:current\n        run_if_flag: extra\n        \
         steps:\n          - run: echo a\n      \
         extra_b:\n        image: cimg/base:current\n        run_if_flag: extra\n        needs: [extra_a]\n        \
         steps:\n          - run: echo b\n",
        &["extra_a", "extra_b"],
    );
}

#[test]
fn a_workflow_whose_only_job_is_gated() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\nflags:\n  extra: {{ subject: '[extra]' }}\nworkflows:\n  ci:\n    jobs:\n{BUILD}  \
             extras:\n    jobs:\n      extra:\n        image: cimg/base:current\n        run_if_flag: extra\n        \
             steps:\n          - run: echo extra\n"
        ),
    )
    .write("src/main.sh", "echo main\n")
    .generate();
    let mut sim = simulator(&repo);
    let plain = pipeline(&mut sim, &push(&repo.commit("A plain commit")));
    assert!(plain.ran("build") && !plain.ran("extra"), "{plain}");
    let flagged = pipeline(&mut sim, &push(&repo.commit("More [extra]")));
    assert!(flagged.ran("extra"), "{flagged}");
}

/// `forks: true` lets a fork's pull request set the flag, so its gated job runs there.
#[test]
fn a_flag_with_forks_runs_its_job_on_a_fork_pull_request() {
    let repo = fixture(
        "  docs: { subject: '[docs]', forks: true }\n",
        "      docs:\n        image: cimg/base:current\n        run_if_flag: docs\n        \
         steps:\n          - run: echo docs\n",
    );
    repo.commit("initial");
    repo.switch("feature", true);
    let sha = repo.commit("Fix the docs [docs]");
    let mut sim = simulator(&repo);
    sim.fork_pull_requests(true);
    let report = pipeline(
        &mut sim,
        &Event::PullRequest {
            number: 7,
            head: "feature".into(),
            base: "main".into(),
            sha,
        },
    );
    assert!(report.ran("docs"), "{report}");
}

/// `run_if_flag` is part of the job's hash, so adding it reruns the job once, and its pass with
/// the flag then skips it.
#[test]
fn adding_run_if_flag_changes_the_hash_once() {
    let lint = "      lint:\n        image: cimg/base:current\n        inputs: ['src/**']\n        \
                steps:\n          - run: echo lint\n";
    let repo = fixture("  extra: { subject: '[extra]' }\n", lint);
    let mut sim = simulator(&repo);
    let first = pipeline(&mut sim, &push(&repo.commit("initial")));
    assert!(first.ran("lint"), "{first}");

    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    repo.write(
        ".cigen/config.yml",
        &config.replace(
            "      lint:\n        image: cimg/base:current\n",
            "      lint:\n        image: cimg/base:current\n        run_if_flag: extra\n",
        ),
    )
    .generate();
    let gated = pipeline(&mut sim, &push(&repo.commit("Gate lint [extra]")));
    assert!(gated.ran("lint"), "its hash changed\n{gated}");
    assert!(!gated.ran("build"), "{gated}");
    let again = pipeline(&mut sim, &push(&repo.commit("Again [extra]")));
    assert!(!again.ran("lint"), "it passed with its new hash\n{again}");
}
