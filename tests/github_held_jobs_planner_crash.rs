//! #1072's question on GitHub Actions. GitHub has no approval job: a job waits for a reviewer
//! through its own `environment:` protection rule, which GitHub applies to that job whatever the
//! plan says, and its `triggers:` become an `if:` on the event, not on the plan. A job `after:`
//! needs it, and runs only once the held job passed, or in a pipeline the held job's triggers
//! leave out. Neither condition reads the plan.
//! When the planner crashes on a branch, a held job that fails (its review rejected, here a
//! step that fails) still holds back the job after it.

mod support;

use cigen_mockci::{Event, Outcome};
use support::fixture_repo::FixtureRepo;
use support::planner::{break_planner, run};
use support::skip::simulator;

#[test]
fn a_crashed_planner_on_a_branch_releases_nothing_after_a_held_job() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    triggers: { pushes: ['**'] }\n    jobs:\n      \
         lint:\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Lint, command: sh src/lint.sh }\n      \
         hold:\n        triggers: { pushes: ['**', '!main'] }\n        \
         github: { environment: production }\n        steps:\n          \
         - run: { name: Hold, command: exit 1 }\n      \
         publish:\n        after: [hold]\n        steps:\n          \
         - run: { name: Publish, command: echo publish }\n",
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    repo.commit("initial");
    repo.switch("feature", true);
    repo.commit("A change");
    let sha = break_planner(
        &repo,
        "        cigen plan --github-hashes",
        "        exit 3\n        cigen plan --github-hashes",
    );
    let mut sim = simulator(&repo);
    let report = run(
        &mut sim,
        &Event::Push {
            branch: "feature".into(),
            sha,
        },
    );
    assert_eq!(
        report.job("cigen_plan").result,
        Outcome::Failure,
        "{report}"
    );
    assert_eq!(report.job("hold").result, Outcome::Failure, "{report}");
    assert_eq!(report.job("publish").result, Outcome::Skipped, "{report}");
    let workflow = std::fs::read_to_string(repo.path().join(support::skip::WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&workflow).unwrap();
    let (hold, publish) = (&workflow["jobs"]["hold"], &workflow["jobs"]["publish"]);
    assert_eq!(hold["environment"], "production", "{hold:?}");
    let condition = hold["if"].as_str().unwrap_or_default();
    assert!(
        !condition.contains("needs."),
        "the hold reads the plan: {condition}"
    );
    assert_eq!(publish["needs"][0], "hold", "{publish:?}");
    // It runs once the hold passed, or where the hold's own triggers leave it out: neither
    // reads the plan.
    let condition = publish["if"].as_str().unwrap_or_default();
    assert!(
        condition.contains("needs.hold.result == 'success'"),
        "{condition}"
    );
    assert!(!condition.contains("cigen_plan"), "{condition}");
}
