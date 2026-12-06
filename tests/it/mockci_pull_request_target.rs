//! mockci's `pull_request_target`, as GitHub runs it since 8 December 2025: the default branch's
//! workflow, at the default branch's latest commit, with secrets and an OIDC token even for a
//! fork's pull request. The pull request's own code runs only when a step checks out
//! `github.event.pull_request.head.sha`.

use crate::support;

use cigen_mockci::{Event, OidcClaims, OidcGrant, OidcProvider, Outcome, Simulator, git};
use std::sync::{Arc, Mutex};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/target.yml";

fn workflow(says: &str) -> String {
    format!(
        r#"on:
  pull_request_target: {{ branches: [main, release] }}
permissions:
  id-token: write
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Base
        env: {{ KEY: "${{{{ secrets.DEPLOY_KEY }}}}" }}
        run: |
          echo "workflow={says}"
          echo "code=$(cat code.txt)"
          echo "sha=$GITHUB_SHA ref=$GITHUB_REF event=$GITHUB_EVENT_NAME"
          echo "secret=${{KEY:-none}} token=${{ACTIONS_ID_TOKEN_REQUEST_URL:+yes}}"
          echo "pr=${{{{ github.event.pull_request.number }}}} head=${{{{ github.head_ref }}}} base=${{{{ github.base_ref }}}}"
      - uses: actions/checkout@v4
        with: {{ ref: "${{{{ github.event.pull_request.head.sha }}}}" }}
      - name: Head
        run: echo "code=$(cat code.txt)"
"#
    )
}

/// Records the claims of every token grant.
#[derive(Clone, Default)]
struct Claims(Arc<Mutex<Vec<OidcClaims>>>);

impl OidcProvider for Claims {
    fn grant(&self, claims: &OidcClaims) -> OidcGrant {
        self.0.lock().unwrap().push(claims.clone());
        OidcGrant {
            request_url: "http://127.0.0.1:9/token?x=1".into(),
            request_token: "request-token".into(),
        }
    }

    fn revoke(&self, _grant: &OidcGrant) {}
}

/// `main` at its second commit, a `release` branch with a workflow of its own, and a fork's
/// branch whose workflow and code differ from both.
struct Repo {
    repo: FixtureRepo,
    main: String,
    head: String,
}

fn repo() -> Repo {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, &workflow("main-1"))
        .write("code.txt", "main-1");
    repo.commit("main 1");
    let run = |args: &[&str]| git::run(args, repo.path()).unwrap();
    run(&["checkout", "--quiet", "-b", "release"]);
    repo.write(WORKFLOW, &workflow("release"))
        .write("code.txt", "release");
    repo.commit("release");
    run(&["checkout", "--quiet", "-b", "fork/feature", "main"]);
    repo.write(WORKFLOW, &workflow("fork"))
        .write("code.txt", "fork");
    let head = repo.commit("fork");
    run(&["checkout", "--quiet", "main"]);
    repo.write(WORKFLOW, &workflow("main-2"))
        .write("code.txt", "main-2");
    let main = repo.commit("main 2");
    Repo { repo, main, head }
}

fn target(number: u64, base: &str, repo: &Repo) -> Event {
    Event::PullRequestTarget {
        number,
        head: "fork/feature".into(),
        head_sha: repo.head.clone(),
        base: base.into(),
        branch: "main".into(),
        sha: repo.main.clone(),
    }
}

#[test]
fn a_forks_pull_request_target_runs_the_default_branchs_workflow_with_secrets_and_a_token() {
    let repo = repo();
    let mut sim = Simulator::new(repo.repo.path()).unwrap();
    let claims = Claims::default();
    sim.secret("DEPLOY_KEY", "hunter2")
        .oidc_provider(claims.clone())
        .fork_pull_requests(true);

    // Into `release`, whose own workflow says otherwise: since December 2025 the default
    // branch's workflow runs, at its latest commit.
    let run = sim.run(WORKFLOW, &target(3, "release", &repo)).unwrap();
    assert!(run.triggered, "{run}");
    assert_eq!(run.conclusion, Outcome::Success, "{run}");
    let base = &run.job("build").step("Base").log;
    assert!(base.contains("workflow=main-2"), "{base}");
    assert!(base.contains("code=main-2"), "{base}");
    assert!(
        base.contains(&format!(
            "sha={} ref=refs/heads/main event=pull_request_target",
            repo.main
        )),
        "{base}"
    );
    assert!(base.contains("secret=hunter2 token=yes"), "{base}");
    assert!(
        base.contains("pr=3 head=fork/feature base=release"),
        "{base}"
    );
    let head = &run.job("build").step("Head").log;
    assert!(head.contains("code=fork"), "{head}");

    let claims = claims.0.lock().unwrap();
    assert_eq!(claims.len(), 1);
    assert_eq!(claims[0].git_ref, "refs/heads/main");
    assert_eq!(claims[0].event_name, "pull_request_target");
    assert_eq!(claims[0].sha, repo.main);
}

#[test]
fn its_branch_filters_match_the_pull_requests_base() {
    let repo = repo();
    let mut sim = Simulator::new(repo.repo.path()).unwrap();
    assert!(
        sim.run(WORKFLOW, &target(3, "main", &repo))
            .unwrap()
            .triggered
    );
    assert!(
        !sim.run(WORKFLOW, &target(3, "dev", &repo))
            .unwrap()
            .triggered
    );
}

#[test]
fn checking_out_a_ref_that_doesnt_exist_fails_the_step() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      \
         - uses: actions/checkout@v4\n        with: { ref: no-such-branch, fetch-depth: 0 }\n",
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let run = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .unwrap();
    assert_eq!(run.conclusion, Outcome::Failure, "{run}");
    let log = &run.job("build").steps[0].log;
    assert!(
        log.contains("no commit or branch `no-such-branch`"),
        "{log}"
    );
}

#[test]
fn checkout_refuses_an_input_it_doesnt_know() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      \
         - uses: actions/checkout@v4\n        with: { refs: main }\n",
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let error = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("has no input `refs`"),
        "{error:#}"
    );
}

#[test]
fn a_second_checkout_leaves_nothing_of_the_first() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      \
         - uses: actions/checkout@v4\n      \
         - run: echo stray > untracked.txt\n      \
         - uses: actions/checkout@v4\n      \
         - name: Look\n        run: test ! -e untracked.txt && echo clean\n",
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let run = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .unwrap();
    assert_eq!(run.conclusion, Outcome::Success, "{run}");
    assert!(run.job("build").step("Look").log.contains("clean"), "{run}");
}
