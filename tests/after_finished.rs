//! A job that waits for others whatever their result (#846), end to end in mockci: it runs
//! after a failure, its success stands in for nothing (the workflow and the gate still fail), and
//! it runs on every push, even when every job it waits for skipped on a pass.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

/// `test` fails when `src/result` says so; `report` waits for every job whatever its result.
fn config(provider: &str, image: &str, workflow: &str, report: &str) -> String {
    format!(
        "provider: {provider}
workflows:
  ci:
{workflow}    jobs:
      build:
        image: {image}
        inputs: ['src/**']
        steps:
          - run: {{ name: Build, command: echo build }}
      test:
        image: {image}
        needs: [build]
        inputs: ['src/**']
        steps:
          - run: {{ name: Test, command: 'test \"$(cat src/result)\" = pass' }}
      report:
        image: {image}
{report}        steps:
          - run: {{ name: Report, command: echo report }}
"
    )
}

const AFTER_ALL: &str = "        after_all: finished\n";

fn fixture(config: &str, result: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/result", result)
        .generate();
    let sha = repo.commit("initial");
    (repo, sha)
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_RUST_DIST_URL", &support::rust_dist_url())
        .runner_env("CIGEN_NODE_DIST_URL", &support::node_dist_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn schedule(sha: &str) -> Event {
    Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

const CIRCLECI: (&str, &str) = ("circleci", "cimg/base:current");
const GITHUB: (&str, &str) = ("github", "ubuntu-latest");

/// On CircleCI: `test` fails, `report` runs after it and passes, and the workflow and the gate
/// still fail.
#[test]
fn circleci_reports_after_a_failure_and_stays_red() {
    let (provider, image) = CIRCLECI;
    let (repo, sha) = fixture(&config(provider, image, "", AFTER_ALL), "fail\n");
    let report = simulator(&repo).run_circleci(&push(&sha)).unwrap();
    assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
    assert_eq!(report.job("report").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
    assert_eq!(
        report.workflows["ci"].conclusion,
        Outcome::Failure,
        "{report}"
    );
}

/// On GitHub Actions, with and without the planner: the same, and the gate doesn't wait for the
/// report.
#[test]
fn github_reports_after_a_failure_and_stays_red() {
    let (provider, image) = GITHUB;
    for workflow in ["", "    skip: planner\n"] {
        let (repo, sha) = fixture(&config(provider, image, workflow, AFTER_ALL), "fail\n");
        let run = simulator(&repo)
            .run(".github/workflows/ci.yml", &push(&sha))
            .unwrap();
        assert_eq!(run.job("test").result, Outcome::Failure, "{run}");
        assert_eq!(run.job("report").result, Outcome::Success, "{run}");
        assert_eq!(run.conclusion, Outcome::Failure, "{run}");
        if !workflow.is_empty() {
            assert_eq!(run.job("cigen_gate").result, Outcome::Failure, "{run}");
        }
    }
}

/// A job it waits for that skipped on its pass counts as finished: the report runs on every push.
#[test]
fn it_runs_when_every_job_it_waits_for_skipped() {
    for (provider, image) in [CIRCLECI, GITHUB] {
        let workflow = if provider == "github" {
            "    skip: planner\n"
        } else {
            ""
        };
        let (repo, sha) = fixture(&config(provider, image, workflow, AFTER_ALL), "pass\n");
        let mut sim = simulator(&repo);
        for attempt in ["first", "second"] {
            let (report, test) = if provider == "circleci" {
                let pipeline = sim.run_circleci(&push(&sha)).unwrap();
                let test = pipeline.workflows["ci"]
                    .jobs
                    .get("test")
                    .map(|job| job.result);
                (pipeline.job("report").result, test)
            } else {
                let run = sim.run(".github/workflows/ci.yml", &push(&sha)).unwrap();
                (run.job("report").result, Some(run.job("test").result))
            };
            assert_eq!(report, Outcome::Success, "{provider} {attempt}");
            if attempt == "second" {
                // Skipped on its pass: left out of the pipeline on CircleCI, skipped on GitHub.
                assert_ne!(test, Some(Outcome::Success), "{provider}: test ran again");
            }
        }
    }
}

/// With `triggers:` on CircleCI: a report for the nightly schedule only is left out of a push's
/// pipeline, and runs after a failure in the schedule's.
#[test]
fn a_scheduled_report_runs_after_a_failure_in_its_schedule() {
    let (provider, image) = CIRCLECI;
    let workflow = "    triggers:\n      pushes: ['**']\n      schedules:\n        - { name: nightly, cron: '0 3 * * *' }\n";
    let report = "        after_all: finished\n        triggers: { schedules: [nightly] }\n";
    let (repo, sha) = fixture(&config(provider, image, workflow, report), "fail\n");
    let mut sim = simulator(&repo);
    let pushed = sim.run_circleci(&push(&sha)).unwrap();
    assert!(
        !pushed.workflows["ci"].jobs.contains_key("report"),
        "{pushed}"
    );
    let scheduled = sim.run_circleci(&schedule(&sha)).unwrap();
    assert_eq!(
        scheduled.job("test").result,
        Outcome::Failure,
        "{scheduled}"
    );
    assert_eq!(
        scheduled.job("report").result,
        Outcome::Success,
        "{scheduled}"
    );
    assert_eq!(
        scheduled.workflows["ci"].conclusion,
        Outcome::Failure,
        "{scheduled}"
    );
}

/// `after: { jobs, when: finished }` names the jobs; CircleCI requires each `terminal`.
#[test]
fn a_named_list_is_required_terminal() {
    let (provider, image) = CIRCLECI;
    let config = config(
        provider,
        image,
        "",
        "        after: { jobs: [test], when: finished }\n",
    );
    let (repo, _) = fixture(&config, "pass\n");
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    assert!(main.contains("- test: terminal"), "{main}");
}

fn error(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config);
    repo.try_generate().unwrap_err()
}

/// What would let it skip or gate, and a job that depends on it, are refused.
#[test]
fn what_would_let_it_skip_or_gate_is_refused() {
    let (provider, image) = CIRCLECI;
    for (report, message) in [
        (
            "        after_all: finished\n        inputs: ['src/**']\n",
            "job `report` waits for jobs whatever their result, so it can't have `inputs`",
        ),
        (
            "        after_all: finished\n        changed_from_main: true\n",
            "so it can't have `changed_from_main`",
        ),
        (
            "        after_all: finished\n        gates: true\n",
            "so no `after_all` job may wait for it",
        ),
        (
            "        after_all: sometimes\n",
            "`after_all` takes `true`, `false` or `finished`, not `sometimes`",
        ),
        (
            "        after: { jobs: [test], when: passed }\n",
            "`after`'s `when` takes `finished`, not `passed`",
        ),
        (
            "        after: { jobs: [test] }\n",
            "`after` as a mapping needs `when: finished`",
        ),
        (
            "        after_all: true\n        after: { jobs: [test], when: finished }\n",
            "Write `after_all: finished`",
        ),
    ] {
        let error = error(&config(provider, image, "", report));
        assert!(error.contains(message), "{report}: {error}");
    }
    let github = config(
        GITHUB.0,
        GITHUB.1,
        "",
        "        after_all: finished\n        skip: in_job\n",
    );
    assert!(
        error(&github).contains("so it can't have `skip`"),
        "{}",
        error(&github)
    );

    let dependent = config(provider, image, "", AFTER_ALL)
        + "      notify:\n        image: cimg/base:current\n        after: [report]\n        steps: [{ run: echo notify }]\n";
    let error = error(&dependent);
    assert!(
        error.contains("job `notify` has `report` in its `after`, but `report` waits for jobs whatever their result"),
        "{error}"
    );
}

/// On GitHub Actions too (#833): the report's `if:` holds the triggers' expression inside
/// `!cancelled()`, so it skips on a push and runs after a failure in the schedule.
#[test]
fn github_scheduled_report_runs_after_a_failure_in_its_schedule() {
    let (provider, image) = GITHUB;
    let workflow = "    skip: planner\n    triggers:\n      pushes: ['**']\n      schedules:\n        - { name: nightly, cron: '0 3 * * *' }\n";
    let report = "        after_all: finished\n        triggers: { schedules: [nightly] }\n";
    let (repo, sha) = fixture(&config(provider, image, workflow, report), "fail\n");
    let pushed = simulator(&repo)
        .run(".github/workflows/ci.yml", &push(&sha))
        .unwrap();
    assert_eq!(pushed.job("report").result, Outcome::Skipped, "{pushed}");
    assert_eq!(pushed.conclusion, Outcome::Failure, "{pushed}");
    let scheduled = simulator(&repo)
        .run(".github/workflows/ci.yml", &schedule(&sha))
        .unwrap();
    assert_eq!(
        scheduled.job("test").result,
        Outcome::Failure,
        "{scheduled}"
    );
    assert_eq!(
        scheduled.job("report").result,
        Outcome::Success,
        "{scheduled}"
    );
    assert_eq!(
        scheduled.job("cigen_gate").result,
        Outcome::Failure,
        "{scheduled}"
    );
}
