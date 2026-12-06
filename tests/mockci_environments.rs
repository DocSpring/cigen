//! mockci's environments, as far as the kache module's tests need them: a job whose
//! `environment` names one sees its secrets in place of repository secrets of the same name, and
//! a name that comes to `''` names none (seen on GitHub: cigen-dev/kache-env-probe runs
//! 47546197557 and 47546197708). Protection rules (deployment branches, reviewers, wait timers)
//! aren't modelled.

mod support;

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
