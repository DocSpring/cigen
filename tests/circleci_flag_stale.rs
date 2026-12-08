//! Commit flags on CircleCI with generated files older than `.cigen/`, end to end in mockci. The
//! plan refuses them (`plan_circleci/stale.rs`), and the setup job then stops before continuing:
//! `ungated.yml` may be just as old, so nothing can say which jobs wait for a flag. No job runs,
//! the job `.cigen/` gates included, and the pipeline is red until someone runs `cigen generate`,
//! on a push and on a scheduled pipeline alike.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport};
use support::fixture_repo::FixtureRepo;

/// `build` runs on every commit; `extra_tests` (with `inputs`) and `extra_lint` (without, so no
/// hash step to stop at) wait for `[extra]`.
const CONFIG: &str = "provider: circleci
flags:
  extra: { subject: '[extra]' }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: echo build }
      extra_tests:
        image: cimg/base:current
        run_if_flag: extra
        inputs: ['src/**']
        steps:
          - run: { name: Extra tests, command: echo extra }
      extra_lint:
        image: cimg/base:current
        run_if_flag: extra
        steps:
          - run: { name: Extra lint, command: echo lint }
";

/// A change to the repository after generating.
type Drift = Box<dyn Fn(&FixtureRepo)>;

const MAIN: &str = ".circleci/main.yml";
const UNGATED: &str = ".circleci/ungated.yml";

/// A repository generated from `CONFIG`, then changed by `drift` (without regenerating, unless
/// it does so itself), committed with `subject` and run as a push, or as a scheduled pipeline
/// (which plans with no flags, from `none/`) when `scheduled`.
fn pipeline(subject: &str, scheduled: bool, drift: impl FnOnce(&FixtureRepo)) -> PipelineReport {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/main.sh", "echo main\n")
        .generate();
    drift(&repo);
    let sha = repo.commit(subject);
    // Every stand-in, the registry's included: a live lookup of `cimg/base:current` could
    // time out under load, or the tag move, between two pipelines (#459).
    let mut sim = support::skip::simulator(&repo);
    sim.circleci_integration(CircleciIntegration::GithubApp);
    let branch = "main".to_string();
    let event = if scheduled {
        Event::OnBranch {
            name: "schedule".into(),
            branch,
            sha,
        }
    } else {
        Event::Push { branch, sha }
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

fn read(repo: &FixtureRepo, path: &str) -> String {
    std::fs::read_to_string(repo.path().join(path)).unwrap()
}

/// The setup job stopped before continuing, saying to regenerate, so no job ran.
fn stopped(case: &str, report: &PipelineReport) {
    assert_eq!(
        report.job("setup").result,
        Outcome::Failure,
        "{case}: {report}"
    );
    for job in ["build", "extra_tests", "extra_lint", "cigen_gate"] {
        assert!(!report.ran(job), "{case}: {job} ran\n{report}");
    }
    let log: String = report
        .job("setup")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect();
    assert!(
        log.contains("run cigen generate and push"),
        "{case}: {report}"
    );
}

/// Each way `.circleci/` can drift from `.cigen/`, on a plain commit and on one that sets the
/// flag. Several of them leave an `ungated.yml` that runs a job `.cigen/` gates, or leaves out
/// one it doesn't, so continuing with it would be wrong, and on a plain commit, green.
#[test]
fn generated_files_older_than_the_config_stop_the_pipeline() {
    let gate_build = |config: &str| {
        config.replace(
            "      build:\n        image: cimg/base:current\n",
            "      build:\n        image: cimg/base:current\n        run_if_flag: extra\n",
        )
    };
    let cases: Vec<(&str, Drift)> = vec![
        // Gated jobs renamed.
        (
            "renamed",
            Box::new(|repo| {
                repo.write(
                    ".cigen/config.yml",
                    &CONFIG
                        .replace("extra_tests:", "extra_suite:")
                        .replace("extra_lint:", "extra_check:"),
                );
            }),
        ),
        // S4: an existing job given `run_if_flag`.
        (
            "newly gated",
            Box::new(move |repo| {
                repo.write(".cigen/config.yml", &gate_build(CONFIG));
            }),
        ),
        // S7: which jobs wait for the flag swapped.
        (
            "swapped",
            Box::new(move |repo| {
                let swapped = gate_build(CONFIG).replace(
                    "      extra_tests:\n        image: cimg/base:current\n        run_if_flag: extra\n",
                    "      extra_tests:\n        image: cimg/base:current\n",
                );
                repo.write(".cigen/config.yml", &swapped);
            }),
        ),
        // S5: a job taken off its flag, which then should run on every commit.
        (
            "ungated",
            Box::new(|repo| {
                repo.write(
                    ".cigen/config.yml",
                    &CONFIG.replacen(
                        "        run_if_flag: extra\n        inputs: ['src/**']\n",
                        "        inputs: ['src/**']\n",
                        1,
                    ),
                );
            }),
        ),
        // S8: main.yml regenerated, ungated.yml left as it was.
        (
            "ungated.yml stale",
            Box::new(move |repo| {
                let old = read(repo, UNGATED);
                repo.write(".cigen/config.yml", &gate_build(CONFIG))
                    .generate();
                repo.write(UNGATED, &old);
            }),
        ),
        // H1: ungated.yml edited by hand into a copy of main.yml.
        (
            "ungated.yml edited",
            Box::new(|repo| {
                let main = read(repo, MAIN);
                repo.write(UNGATED, &main);
            }),
        ),
    ];
    // A scheduled pipeline plans from `none/`, so its marker is there: it stops too.
    let runs = [
        ("A plain commit", false),
        ("Check more [extra]", false),
        ("Check more [extra]", true),
    ];
    for (case, drift) in &cases {
        for (subject, scheduled) in runs {
            let report = pipeline(subject, scheduled, |repo| drift(repo));
            stopped(
                &format!("{case}, {subject:?}, scheduled {scheduled}"),
                &report,
            );
        }
    }
}
