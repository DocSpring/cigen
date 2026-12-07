//! Variant flags on CircleCI, end to end in mockci: a flag with `values` that jobs read as
//! `${{ flags.<name> }}`. The commit's subject picks the value (the default, or the other when it
//! sets the flag); the value goes into the hash of the jobs that read it and of no other job, so
//! a pass with one value never skips a run with the other. A fork's pull request and a scheduled
//! pipeline always get the default.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = r#"provider: circleci
flags:
  cloud: { subject: '[cloud]', values: [home, cloud], default: home }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: 'echo "target=${{ flags.cloud }}"' }
      lint:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Lint, command: echo lint }
"#;

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/main.sh", "echo main\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn pipeline(sim: &mut Simulator, event: &Event) -> PipelineReport {
    let report = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

/// The value `build` ran with, from its log.
fn target(report: &PipelineReport) -> String {
    let log: String = report
        .job("build")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect();
    log.lines()
        .find_map(|line| line.trim().strip_prefix("target="))
        .unwrap_or_else(|| panic!("build printed no target\n{report}"))
        .to_string()
}

#[test]
fn the_subject_picks_the_value_and_only_jobs_that_read_it_rerun() {
    let repo = fixture();
    let mut sim = simulator(&repo);

    let home = pipeline(&mut sim, &push(&repo.commit("initial")));
    assert_eq!(target(&home), "home");
    assert!(home.ran("lint"), "{home}");

    // The same files, with the flag: build reads it, so it runs with the other value; lint
    // doesn't, so its pass from the first pipeline skips it.
    let cloud = pipeline(&mut sim, &push(&repo.commit("Deploy [cloud]")));
    assert_eq!(target(&cloud), "cloud", "{cloud}");
    assert!(!cloud.ran("lint"), "lint doesn't read the flag\n{cloud}");

    // Each value's pass skips its own value only.
    let plain = pipeline(&mut sim, &push(&repo.commit("A plain commit")));
    assert!(!plain.ran("build"), "home passed before\n{plain}");
    assert!(!plain.ran("lint"), "{plain}");
    let again = pipeline(&mut sim, &push(&repo.commit("Again [cloud]")));
    assert!(!again.ran("build"), "cloud passed before\n{again}");
}

#[test]
fn a_change_reruns_a_job_that_reads_the_flag_with_either_value() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    pipeline(&mut sim, &push(&repo.commit("initial [cloud]")));
    repo.write("src/main.sh", "echo changed\n");
    let changed = pipeline(&mut sim, &push(&repo.commit("Change it [cloud]")));
    assert_eq!(target(&changed), "cloud");
    assert!(changed.ran("lint"), "{changed}");
}

#[test]
fn a_fork_pull_request_gets_the_default() {
    let repo = fixture();
    repo.commit("initial");
    repo.switch("feature", true);
    let sha = repo.commit("From a fork [cloud]");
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
    assert_eq!(target(&report), "home", "{report}");
}

#[test]
fn a_scheduled_pipeline_gets_the_default() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("Nightly [cloud]");
    let report = pipeline(
        &mut sim,
        &Event::OnBranch {
            name: "schedule".into(),
            branch: "main".into(),
            sha,
        },
    );
    assert_eq!(target(&report), "home", "{report}");
}
