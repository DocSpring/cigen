//! The checkout guard (`cigen::checkout_guard`, #32). On GitHub Actions, `cigen hash` and
//! `cigen plan` check that the checkout left `$GITHUB_SHA` with no tracked file changed. When it
//! didn't, each hash is a value used once and the job runs. When it did, nothing changes:
//! under every trigger mockci runs, a commit that already passed still skips, in either mode.

mod support;

#[path = "checkout_guard/commit.rs"]
mod commit;

use cigen_mockci::{Event, Outcome, RunReport};
use serde_yaml::Value;
use support::planner::fixture_with;
use support::planner_steps::{
    planned_fixture_workflows, repository, run_step_printing, step_script,
};
use support::skip::{WORKFLOW, push, simulator};

/// Every trigger, as `on:` entries for the planner fixture's workflow.
const ON: &str = "        push: { branches: [main] }\n        pull_request: {}\n        \
                  merge_group: {}\n        workflow_dispatch: {}\n        \
                  pull_request_target: {}\n        workflow_run: { workflows: [other] }\n";

/// Every job in the run passed, or was left out by the plan.
fn green(run: &RunReport) {
    for (id, job) in &run.jobs {
        assert!(
            matches!(job.result, Outcome::Success | Outcome::Skipped),
            "{id}\n{run}"
        );
    }
}

/// The jobs whose own step ran.
fn ran(run: &RunReport) -> Vec<&'static str> {
    [
        ("build", "Build"),
        ("test", "Run tests"),
        ("docs", "Build docs"),
    ]
    .into_iter()
    .filter(|(job, step)| {
        run.jobs.get(*job).is_some_and(|job| {
            job.steps
                .iter()
                .any(|s| s.name == *step && s.outcome != Outcome::Skipped)
        })
    })
    .map(|(job, _)| job)
    .collect()
}

fn events(sha: &str) -> Vec<Event> {
    vec![
        push(sha),
        Event::Dispatch {
            branch: "main".into(),
            sha: sha.into(),
            inputs: Default::default(),
        },
        Event::PullRequest {
            number: 1,
            head: "feature".into(),
            base: "main".into(),
            sha: sha.into(),
        },
        Event::MergeGroup {
            number: 1,
            base: "main".into(),
            sha: sha.into(),
        },
        Event::PullRequestTarget {
            number: 1,
            head: "feature".into(),
            head_sha: sha.into(),
            base: "main".into(),
            branch: "main".into(),
            sha: sha.into(),
        },
        Event::OnBranch {
            name: "workflow_run".into(),
            branch: "main".into(),
            sha: sha.into(),
        },
    ]
}

#[test]
fn under_every_trigger_a_passed_commit_still_skips() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for mode in ["planner", "in_job"] {
        let repo = fixture_with("", ON);
        let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
        repo.write(
            ".cigen/config.yml",
            &config.replace("skip: planner", &format!("skip: {mode}")),
        )
        .write("src/build.sh", "echo build\n")
        .write("tests/test.sh", "echo test\n")
        .write("docs/build.sh", "echo docs\n")
        .generate();
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        green(&first);
        assert_eq!(ran(&first), ["build", "test", "docs"], "{mode}\n{first}");

        for event in events(&sha) {
            let report = sim.run(WORKFLOW, &event).unwrap();
            green(&report);
            let name = event.name().to_string();
            assert!(ran(&report).is_empty(), "{mode} {name}\n{report}");
            assert!(
                !report.to_string().contains("the hash wouldn't stand for"),
                "{mode} {name}\n{report}"
            );
        }
    }
}

#[test]
fn the_planner_checks_the_checkout_too() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let (path, fixture_root) = planned_fixture_workflows()
        .into_iter()
        .next()
        .expect("a fixture with a planner");
    let workflow: Value = serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let repo = repository(&fixture_root);
    let head = String::from_utf8(
        std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(repo.path())
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    let plan = |sha: &str| {
        let (script, mut env) = step_script(&workflow, "cigen_plan", "hashes");
        env.push(("GITHUB_ACTIONS".into(), "true".into()));
        env.push(("GITHUB_SHA".into(), sha.into()));
        env.push(("RUNNER_OS".into(), "Linux".into()));
        let (outputs, stdout, stderr) = run_step_printing(repo.path(), (script, env));
        (outputs, stdout + &stderr)
    };
    let hashes = |outputs: &std::collections::BTreeMap<String, String>| -> Vec<(String, String)> {
        outputs
            .iter()
            .filter(|(name, _)| name.starts_with("hash_"))
            .map(|(name, hash)| (name.clone(), hash.clone()))
            .collect()
    };
    let (outputs, printed) = plan(&head);
    let right = hashes(&outputs);
    assert!(!right.is_empty(), "{}", path.display());
    assert!(!printed.contains("::warning"), "{printed}");
    assert_eq!(
        right,
        hashes(&plan(&head).0),
        "the commit under test hashes the same each run"
    );

    let wrong = "0000000000000000000000000000000000000000";
    let (outputs, printed) = plan(wrong);
    assert!(printed.contains("the checkout left commit"), "{printed}");
    assert!(printed.contains("the planner planned no job"), "{printed}");
    assert!(
        outputs
            .iter()
            .filter(|(name, _)| name.starts_with("hash_"))
            .all(|(_, value)| value.starts_with("unplanned-checkout-not-the-commit-")),
        "{outputs:?}"
    );
    let first = hashes(&outputs);
    let second = hashes(&plan(wrong).0);
    for ((job, right), ((_, once), (_, again))) in right.iter().zip(first.iter().zip(&second)) {
        assert_ne!(once, right, "{job}");
        assert_ne!(once, again, "{job}: a value used once");
    }
}
