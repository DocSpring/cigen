//! mockci's checks report: what branch protection sees for a commit, so scenarios can assert
//! which checks are required and that none of them shows as skipped.

use crate::support;

use cigen_mockci::{Check, Checks, Event, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

const STATES: &str = r#"on: push
jobs:
  build:
    name: Build
    runs-on: ubuntu-latest
    steps:
      - run: test "$GITHUB_RUN_ATTEMPT" != 1
  test:
    needs: build
    runs-on: ubuntu-latest
    steps:
      - run: 'true'
  docs:
    if: false
    runs-on: ubuntu-latest
    steps:
      - run: 'true'
  lint:
    runs-on: ubuntu-latest
    steps:
      - run: 'true'
"#;

#[test]
fn checks_show_what_branch_protection_sees() {
    let repo = FixtureRepo::new();
    repo.write(".github/workflows/ci.yml", STATES);
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let event = Event::Push {
        branch: "main".into(),
        sha,
    };
    let first = sim.run(".github/workflows/ci.yml", &event).unwrap();
    let checks = first.checks();
    // A job's `name:` names its check.
    assert_eq!(checks.get("Build"), Check::Failure, "{checks}");
    assert_eq!(checks.get("build"), Check::Pending, "{checks}");
    // A job skipped because a job it needs failed, and one skipped by its `if:`.
    assert_eq!(checks.get("test"), Check::Skipped, "{checks}");
    assert_eq!(checks.get("docs"), Check::Skipped, "{checks}");
    assert_eq!(checks.get("lint"), Check::Success, "{checks}");
    // GitHub counts skipped as passing, which is why a gate must never be skipped.
    assert!(checks.satisfies(&["lint", "docs"]));
    assert!(!checks.satisfies(&["lint", "Build"]));
    assert!(
        !checks.satisfies(&["cigen_gate"]),
        "a check nothing reports stays pending"
    );

    // After "re-run failed jobs", the latest attempt's checks are the ones that count.
    let second = sim.rerun_failed(&first).unwrap();
    let checks = Checks::from_runs([&first, &second]);
    assert_eq!(checks.get("Build"), Check::Success, "{checks}");
    assert_eq!(checks.get("test"), Check::Success, "{checks}");
    assert_eq!(checks.get("docs"), Check::Skipped, "{checks}");
}

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\ninput_groups:\n  app:\n    - \"src/**/*\"\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: rust:latest\ninputs: \"@app\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    repo
}

/// Today's in-job flow: a job that skips still starts and exits early, so its check is a
/// success, never "skipped", and requiring it works. A workflow that doesn't start leaves it
/// pending.
#[test]
fn the_in_job_flow_reports_success_for_a_skipped_job() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let ran = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(ran.checks().get("test"), Check::Success, "{ran}");

    let skipped = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        skipped.job("test").ran(support::skip::SKIP_STEP),
        "{skipped}"
    );
    let checks = skipped.checks();
    assert_eq!(checks.get("test"), Check::Success, "{checks}");
    assert!(checks.all().values().all(|check| *check != Check::Skipped));
    assert!(checks.satisfies(&["test"]));

    repo.switch("feature", true);
    let feature = repo.commit("feature");
    let event = Event::Push {
        branch: "feature".into(),
        sha: feature,
    };
    let not_started = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(not_started.checks().get("test"), Check::Pending);
}
