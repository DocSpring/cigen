//! A job's `triggers:` on GitHub Actions (#833), end to end in mockci: the job's `if:` holds
//! only in the runs of its workflow they name, read from the run's own facts (the event, the
//! ref or base branch, the schedule's cron). A job that runs `after` a left-out job still runs,
//! the gate passes, and a job that needs a limited one must be left out of the same runs.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use std::collections::BTreeMap;
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// One job for each kind of trigger, behind a build, with a notice after two of them.
fn config(skip: &str) -> String {
    format!(
        "provider: github
workflows:
  ci:
{skip}    triggers:
      pushes: ['**']
      tags: ['v*']
      pull_requests: [main]
      schedules:
        - {{ name: nightly, cron: '0 3 * * *' }}
        - {{ name: weekly, cron: '0 4 * * 0' }}
      manual: true
    jobs:
      build:
        image: ubuntu-latest
        inputs: ['src/**']
        steps:
          - run: {{ name: Build, command: sh src/build.sh }}
      preview:
        image: ubuntu-latest
        needs: [build]
        triggers:
          pushes: ['**', '!main']
        inputs: ['src/**']
        steps:
          - run: {{ name: Deploy, command: echo deploy }}
      release:
        image: ubuntu-latest
        needs: [build]
        triggers:
          tags: ['v*']
        inputs: ['src/**']
        steps:
          - run: {{ name: Release, command: echo release }}
      review:
        image: ubuntu-latest
        triggers:
          pull_requests: [main]
        inputs: ['src/**']
        steps:
          - run: {{ name: Review, command: echo review }}
      report:
        image: ubuntu-latest
        triggers:
          schedules: [nightly]
        inputs: ['src/**']
        steps:
          - run: {{ name: Report, command: echo report }}
      by_hand:
        image: ubuntu-latest
        triggers:
          manual: true
        inputs: ['src/**']
        steps:
          - run: {{ name: By hand, command: echo by hand }}
      notify:
        image: ubuntu-latest
        after: [preview, release]
        inputs: ['src/**']
        steps:
          - run: {{ name: Notify, command: echo notify }}
"
    )
}

const LIMITED: [&str; 5] = ["preview", "release", "review", "report", "by_hand"];

fn fixture(skip: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(skip))
        .write("src/build.sh", "echo build\n")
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
    sim
}

fn schedule(sha: &str) -> Event {
    Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// The events of every kind the workflow runs on, each with the limited jobs it takes. A
/// schedule's entry carries its cron.
fn events(sha: &str) -> Vec<(&'static str, Event, Option<&'static str>, Vec<&'static str>)> {
    let sha = sha.to_string();
    vec![
        (
            "push to main",
            Event::Push {
                branch: "main".into(),
                sha: sha.clone(),
            },
            None,
            vec![],
        ),
        (
            "push to a feature branch",
            Event::Push {
                branch: "feature/x".into(),
                sha: sha.clone(),
            },
            None,
            vec!["preview"],
        ),
        (
            "tag v1.0",
            Event::TagPush {
                tag: "v1.0".into(),
                sha: sha.clone(),
            },
            None,
            vec!["release"],
        ),
        (
            "pull request into main",
            Event::PullRequest {
                number: 7,
                head: "feature/x".into(),
                base: "main".into(),
                sha: sha.clone(),
            },
            None,
            vec!["review"],
        ),
        (
            "merge group for main",
            Event::MergeGroup {
                number: 7,
                base: "main".into(),
                sha: sha.clone(),
            },
            None,
            vec!["review"],
        ),
        (
            "nightly schedule",
            schedule(&sha),
            Some("0 3 * * *"),
            vec!["report"],
        ),
        ("weekly schedule", schedule(&sha), Some("0 4 * * 0"), vec![]),
        (
            "run by hand",
            Event::Dispatch {
                branch: "main".into(),
                sha: sha.clone(),
                inputs: BTreeMap::new(),
            },
            None,
            vec!["by_hand"],
        ),
    ]
}

fn run(repo: &FixtureRepo, event: &Event, cron: Option<&str>) -> RunReport {
    let mut sim = simulator(repo);
    if let Some(cron) = cron {
        sim.github_schedule(cron);
    }
    let run = sim.run(WORKFLOW, event).expect("run the workflow");
    assert!(run.triggered, "{run}");
    run
}

fn each_trigger_kind(skip: &str, gate: Option<&str>) {
    let (repo, sha) = fixture(skip);
    for (what, event, cron, takes) in events(&sha) {
        let run = run(&repo, &event, cron);
        for job in LIMITED {
            let expected = if takes.contains(&job) {
                Outcome::Success
            } else {
                Outcome::Skipped
            };
            assert_eq!(run.job(job).result, expected, "{what}: `{job}`\n{run}");
        }
        for job in ["build", "notify"] {
            assert_eq!(
                run.job(job).result,
                Outcome::Success,
                "{what}: `{job}`\n{run}"
            );
        }
        if let Some(gate) = gate {
            assert_eq!(run.job(gate).result, Outcome::Success, "{what}\n{run}");
        }
        assert_eq!(run.conclusion, Outcome::Success, "{what}\n{run}");
    }
}

/// Each kind of trigger: a push to a branch or of a tag, a pull request and its merge group, a
/// schedule told apart from another by its cron, and a run by hand.
#[test]
fn a_job_runs_only_in_the_runs_its_triggers_name() {
    each_trigger_kind("", None);
}

/// The same under the planner: a left-out job's skip is explained, so the gate passes, and a
/// job `after` it runs.
#[test]
fn the_gate_passes_with_left_out_jobs() {
    each_trigger_kind("    skip: planner\n", Some("cigen_gate"));
}

/// The guard behind a left-out job reads why it's out of the run, never its result: when a
/// job its triggers take fails, the job `after` it doesn't run.
#[test]
fn a_job_after_one_that_should_have_run_waits_for_its_success() {
    for skip in ["", "    skip: planner\n"] {
        let (repo, _) = fixture(skip);
        let failing = config(skip).replace("echo deploy", "exit 1");
        repo.write(".cigen/config.yml", &failing).generate();
        let sha = repo.commit("break the preview");
        let run = run(
            &repo,
            &Event::Push {
                branch: "feature/x".into(),
                sha,
            },
            None,
        );
        assert_eq!(run.job("preview").result, Outcome::Failure, "{run}");
        assert_eq!(run.job("notify").result, Outcome::Skipped, "{run}");
        assert_eq!(run.conclusion, Outcome::Failure, "{run}");
    }
}

fn error(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config);
    repo.try_generate().unwrap_err()
}

/// A job that needs a limited job and is left in runs it's left out of would be skipped there
/// with it: refused, as on CircleCI.
#[test]
fn a_dependent_left_in_is_refused() {
    let left_in = config("").replace(
        "      notify:",
        "      smoke_test:\n        image: ubuntu-latest\n        needs: [preview]\n        steps: [{ run: echo smoke }]\n      notify:",
    );
    let error = error(&left_in);
    assert!(
        error.contains("job `smoke_test` needs `preview`, which is left out of every pipeline but pushes ['**', '!main'], but `smoke_test` isn't"),
        "{error}"
    );
}

/// What a GitHub expression can't test exactly is refused with what to write.
#[test]
fn github_refuses_what_an_expression_cant_test() {
    let job = |triggers: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    triggers:\n      pushes: ['**']\n      pull_requests: true\n      schedules:\n        - {{ name: nightly, cron: '0 3 * * *' }}\n        - {{ name: cleanup, cron: '0 3 * * *' }}\n    jobs:\n      deploy:\n        image: ubuntu-latest\n        triggers: {triggers}\n        steps: [{{ run: make }}]\n"
        )
    };
    for (triggers, message) in [
        (
            "{ pushes: ['release-*-rc'] }",
            "GitHub Actions can't test `release-*-rc` in a job's `if:`",
        ),
        (
            "{ pushes: ['release/*'] }",
            "GitHub Actions can't test `release/*` in a job's `if:`",
        ),
        (
            "{ pull_requests: ['release-*'] }",
            "GitHub Actions can't test `release-*` in a job's `if:`",
        ),
        (
            "{ schedules: [nightly] }",
            "schedule `nightly` has the same cron as `cleanup` (`0 3 * * *`)",
        ),
    ] {
        let error = error(&job(triggers));
        assert!(error.contains(message), "{triggers}: {error}");
    }
    // Both schedules of one cron together are fine.
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &job("{ schedules: [nightly, cleanup], pushes: ['v*', 'release/**', '!release/old'] }"),
    );
    repo.try_generate()
        .unwrap_or_else(|error| panic!("{error}"));
}

/// GitHub compares strings in an expression without regard to case, unlike its `on:` filters
/// (STATUS, known problems). A push to `Main` starts the workflow, which takes every branch,
/// but `preview`'s `!main` leaves it out there too, and the gate counts the skip as explained.
#[test]
fn names_match_without_regard_to_case() {
    let (repo, sha) = fixture("    skip: planner\n");
    let run = run(
        &repo,
        &Event::Push {
            branch: "Main".into(),
            sha,
        },
        None,
    );
    assert_eq!(run.job("preview").result, Outcome::Skipped, "{run}");
    assert_eq!(run.job("notify").result, Outcome::Success, "{run}");
    assert_eq!(run.job("cigen_gate").result, Outcome::Success, "{run}");
}
