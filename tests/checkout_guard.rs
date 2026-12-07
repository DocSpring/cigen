//! The checkout guard (`cigen::checkout_guard`, #32). On GitHub Actions, `cigen hash` and
//! `cigen plan` check that the checkout left `$GITHUB_SHA` with no tracked file changed. When it
//! didn't, each hash is a value used once and the job runs. When it did, nothing changes:
//! under every trigger mockci runs, a commit that already passed still skips, in either mode.

mod support;

use cigen_mockci::{Event, Outcome, RunReport};
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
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

/// A fixture with two commits, checked out at the second: (repo, first, second).
fn two_commits() -> (FixtureRepo, String, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         inputs: ['src/**']\n        steps:\n          - run: sh src/build.sh\n",
    )
    .write("src/build.sh", "echo one\n");
    let first = repo.commit("one");
    repo.write("src/build.sh", "echo two\n");
    let second = repo.commit("two");
    (repo, first, second)
}

/// `cigen hash --job build` as a GitHub job runs it (`sha` as `GITHUB_SHA`, or off GitHub
/// Actions): its hash and everything it printed.
fn hash(repo: &FixtureRepo, sha: Option<&str>) -> (String, String) {
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .args(["hash", "--job", "build"]);
    if let Some(sha) = sha {
        command.env("GITHUB_ACTIONS", "true").env("GITHUB_SHA", sha);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let printed = stdout.clone() + &String::from_utf8(output.stderr).unwrap();
    (stdout.lines().last().unwrap().to_string(), printed)
}

#[test]
fn the_commit_under_test_hashes_as_it_does_anywhere_else() {
    let (repo, _, second) = two_commits();
    let (local, _) = hash(&repo, None);
    let (on_actions, printed) = hash(&repo, Some(&second));
    assert_eq!(on_actions, local, "{printed}");
    assert!(!printed.contains("warning"), "{printed}");
}

#[test]
fn another_commit_checked_out_hashes_a_value_used_once() {
    let (repo, first, second) = two_commits();
    let (once, printed) = hash(&repo, Some(&first));
    assert!(
        printed.contains(&format!("the checkout left commit {second}, not {first}")),
        "{printed}"
    );
    let (again, _) = hash(&repo, Some(&first));
    assert_ne!(once, again, "each run's hash is its own");
    assert_ne!(once, hash(&repo, None).0);
}

#[test]
fn a_changed_tracked_file_hashes_a_value_used_once() {
    let (repo, _, second) = two_commits();
    // The first commit's script, as a checkout that left the wrong files would.
    repo.write("src/build.sh", "echo one\n");
    let (once, printed) = hash(&repo, Some(&second));
    assert!(printed.contains("1 tracked file(s) differ"), "{printed}");
    assert_ne!(once, hash(&repo, Some(&second)).0);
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
