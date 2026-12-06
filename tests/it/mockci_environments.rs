//! mockci's environments, as far as the kache module's tests need them: a job whose
//! `environment` names one sees its secrets in place of repository secrets of the same name, and
//! a name that comes to `''` names none (seen on GitHub: cigen-dev/kache-env-probe runs
//! 47546197557 and 47546197708). An environment's deployment branches (`environment_branches`)
//! refuse a job on any other ref before its first step, with `deployment: false` too
//! (cigen-dev/env-branch-probe run 47611909815). Reviewers and wait timers aren't modelled.

use crate::support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/env.yml";

fn repo(environment: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        &format!(
            r#"on: {{ push: {{}}, pull_request: {{}} }}
jobs:
  build:
    runs-on: ubuntu-latest
    environment: {environment}
    steps:
      - name: Which
        env: {{ KEY: "${{{{ secrets.KEY }}}}", OTHER: "${{{{ secrets.OTHER }}}}" }}
        run: echo "key=${{KEY:-none}} other=${{OTHER:-none}}"
"#
        ),
    );
    let sha = repo.commit("initial");
    (repo, sha)
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.secret("KEY", "repo")
        .secret("OTHER", "repo-other")
        .environment_secret("write", "KEY", "env");
    sim
}

fn push(branch: &str, sha: &str) -> Event {
    Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    }
}

const BY_BRANCH: &str =
    "{ name: \"${{ github.ref == 'refs/heads/main' && 'write' || '' }}\", deployment: false }";

#[test]
fn an_environment_named_by_an_expression_overrides_only_its_own_secrets() {
    let (repo, sha) = repo(BY_BRANCH);
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push("main", &sha)).unwrap();
    let job = run.job("build");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert_eq!(job.environment.as_deref(), Some("write"), "{run}");
    let log = &job.step("Which").log;
    assert!(log.contains("key=env other=repo-other"), "{log}");
}

#[test]
fn an_environment_name_of_nothing_names_no_environment() {
    let (repo, sha) = repo(BY_BRANCH);
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push("other", &sha)).unwrap();
    let job = run.job("build");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert_eq!(job.environment, None, "{run}");
    let log = &job.step("Which").log;
    assert!(log.contains("key=repo other=repo-other"), "{log}");
}

#[test]
fn a_plain_environment_name_and_a_fork_without_secrets() {
    let (repo, sha) = repo("write");
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push("other", &sha)).unwrap();
    assert!(
        run.job("build").step("Which").log.contains("key=env"),
        "{run}"
    );

    sim.fork_pull_requests(true);
    let pull = Event::PullRequest {
        number: 1,
        head: "fork/feature".into(),
        base: "main".into(),
        sha,
    };
    let run = sim.run(WORKFLOW, &pull).unwrap();
    let log = &run.job("build").step("Which").log;
    assert!(log.contains("key=none other=none"), "{log}");
}

/// A workflow with one job per way of naming `write`, on every event the rules treat apart.
fn guarded_repo() -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    let job = |environment: &str| {
        format!(
            r#"    runs-on: ubuntu-latest
    environment: {environment}
    steps:
      - name: Which
        env: {{ KEY: "${{{{ secrets.KEY }}}}" }}
        run: echo "key=${{KEY:-none}}"
"#
        )
    };
    repo.write(
        WORKFLOW,
        &format!(
            "on: {{ push: {{}}, pull_request: {{}}, pull_request_target: {{}} }}\njobs:\n  no_deployment:\n{}  named:\n{}  none:\n    runs-on: ubuntu-latest\n    steps:\n      - name: Which\n        env: {{ KEY: \"${{{{ secrets.KEY }}}}\" }}\n        run: echo \"key=${{KEY:-none}}\"\n",
            job("{ name: write, deployment: false }"),
            job("write"),
        ),
    );
    let sha = repo.commit("initial");
    (repo, sha)
}

fn guarded(repo: &FixtureRepo, branches: &[&str]) -> Simulator {
    let mut sim = simulator(repo);
    sim.environment_branches("write", branches);
    sim
}

#[test]
fn a_job_on_an_allowed_branch_gets_the_environment_with_or_without_a_deployment() {
    let (repo, sha) = guarded_repo();
    let mut sim = guarded(&repo, &["main"]);
    let run = sim.run(WORKFLOW, &push("main", &sha)).unwrap();
    for id in ["no_deployment", "named"] {
        let job = run.job(id);
        assert_eq!(job.result, Outcome::Success, "{run}");
        assert_eq!(job.environment.as_deref(), Some("write"), "{run}");
        assert!(job.step("Which").log.contains("key=env"), "{run}");
    }
}

/// GitHub refuses the job before its first step, `deployment: false` or not, and the job fails
/// (cigen-dev/env-branch-probe runs 47611909815 and 47611909543). Its secrets never reach it.
#[test]
fn a_job_on_another_ref_is_refused_before_its_first_step() {
    let (repo, sha) = guarded_repo();
    let mut sim = guarded(&repo, &["main"]);
    let pull = Event::PullRequest {
        number: 1,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.clone(),
    };
    for (event, shown) in [
        (push("feature", &sha), "feature"),
        (pull, "refs/pull/1/merge"),
    ] {
        let run = sim.run(WORKFLOW, &event).unwrap();
        for id in ["no_deployment", "named"] {
            let job = run.job(id);
            assert_eq!(job.result, Outcome::Failure, "{run}");
            assert!(job.steps.is_empty(), "{run}");
            assert_eq!(job.environment, None, "{run}");
            assert_eq!(
                job.error.as_deref(),
                Some(
                    format!(
                        "Branch \"{shown}\" is not allowed to deploy to write due to environment protection rules."
                    )
                    .as_str()
                ),
                "{run}"
            );
        }
        // A job naming no environment runs with the repository's secrets.
        let none = run.job("none");
        assert_eq!(none.result, Outcome::Success, "{run}");
        assert!(none.step("Which").log.contains("key=repo"), "{run}");
    }
}

/// `pull_request_target` runs on the default branch's ref, so the default branch's rule lets it
/// in (GitHub, 8 December 2025): only the workflow on that branch can name the environment.
#[test]
fn pull_request_target_is_matched_as_the_default_branch() {
    let (repo, sha) = guarded_repo();
    let mut sim = guarded(&repo, &["main"]);
    let event = Event::PullRequestTarget {
        number: 1,
        head: "feature".into(),
        head_sha: sha.clone(),
        base: "main".into(),
        branch: "main".into(),
        sha,
    };
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(run.job("named").result, Outcome::Success, "{run}");
    assert!(
        run.job("named").step("Which").log.contains("key=env"),
        "{run}"
    );
}

/// GitHub's branch patterns: `*` stops at `/`, `**` doesn't.
#[test]
fn branch_patterns_match_as_on_github() {
    let (repo, sha) = guarded_repo();
    for (patterns, branch, allowed) in [
        (&["release/*"][..], "release/1.0", true),
        (&["release/*"][..], "release/1.0/hotfix", false),
        (&["release/**"][..], "release/1.0/hotfix", true),
        (&["main", "release/*"][..], "main", true),
        (&["mai"][..], "main", false),
        (&["*"][..], "feature", true),
    ] {
        let mut sim = guarded(&repo, patterns);
        let run = sim.run(WORKFLOW, &push(branch, &sha)).unwrap();
        let expected = if allowed {
            Outcome::Success
        } else {
            Outcome::Failure
        };
        assert_eq!(
            run.job("named").result,
            expected,
            "{patterns:?} {branch}: {run}"
        );
    }
}
