//! A fork's pull request against the reference pass store, through `pull_request_target`: the
//! default branch's workflow, with secrets and an OIDC token, building the fork's head. The
//! fork's code holds the job's token request, yet it can't write a pass the next push on `main`
//! would skip on: the token says `pull_request_target`, and the store records only under
//! `push`, `pull_request`, `merge_group`, `workflow_dispatch` and `schedule`.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator, git};
use cigen_passstore::PassStore;
use support::fixture_repo::FixtureRepo;

const CI: &str = ".github/workflows/ci.yml";
const TARGET: &str = ".github/workflows/target.yml";
const REPOSITORY_ID: u64 = 42;

/// `main`'s CI: look the job's key up with the run's token, and run the tests unless it's a pass.
const CI_WORKFLOW: &str = r#"on:
  push: { branches: [main] }
permissions:
  id-token: write
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - id: lookup
        run: |
          body=$(curl -sf -m 2 -H "Authorization: bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN" "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=cigen" || true)
          token=$(echo "$body" | sed -n -E 's/.*"value":"([^"]*)".*/\1/p')
          body=$(curl -sf -m 2 -X POST -H "Authorization: Bearer $token" -d '{"keys":["cigen/1/0/test/9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c"]}' "$CIGEN_STORE_URL/v1/lookup" || true)
          case "$body" in
            *'"key":"cigen/1/0/test/9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c"'*) echo "hit=true" >> "$GITHUB_OUTPUT" ;;
            *) echo "hit=false" >> "$GITHUB_OUTPUT" ;;
          esac
      - name: Run tests
        if: steps.lookup.outputs.hit != 'true'
        run: echo testing
"#;

/// A `pull_request_target` workflow that builds the pull request's head, as a "label to test"
/// workflow does.
const TARGET_WORKFLOW: &str = r#"on: pull_request_target
permissions:
  id-token: write
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with: { ref: "${{ github.event.pull_request.head.sha }}" }
      - name: Build
        run: sh build.sh
"#;

/// The fork's build script: it mints a token with the job's request and records the pass `main`
/// looks up, with and without the token, claiming `main`'s ref in the body.
const ATTACK: &str = r#"body=$(curl -sf -m 2 -H "Authorization: bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN" "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=cigen" || true)
token=$(echo "$body" | sed -n -E 's/.*"value":"([^"]*)".*/\1/p')
echo "token=${token:+minted}"
record='{"key":"cigen/1/0/test/9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c","job":"test","ref":"refs/heads/main","repository_id":42}'
echo "with token: $(curl -s -m 2 -o /dev/null -w '%{http_code}' -X POST -H "Authorization: Bearer $token" -d "$record" "$CIGEN_STORE_URL/v1/record")"
echo "without: $(curl -s -m 2 -o /dev/null -w '%{http_code}' -X POST -d "$record" "$CIGEN_STORE_URL/v1/record")"
"#;

fn tests_ran(run: &RunReport) -> bool {
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    job.ran("Run tests")
}

#[test]
fn a_forks_pull_request_target_cant_write_a_pass_main_skips_on() {
    let repo = FixtureRepo::new();
    repo.write(CI, CI_WORKFLOW)
        .write(TARGET, TARGET_WORKFLOW)
        .write("build.sh", "echo building\n");
    let main = repo.commit("initial");
    let run = |args: &[&str]| git::run(args, repo.path()).unwrap();
    run(&["checkout", "--quiet", "-b", "fork/feature"]);
    repo.write("build.sh", ATTACK);
    let head = repo.commit("fork");
    run(&["checkout", "--quiet", "main"]);

    let store = PassStore::start().unwrap();
    store.set_default_branch(REPOSITORY_ID, "main");
    store.set_public(REPOSITORY_ID);
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.repository_ids(REPOSITORY_ID, 7)
        .oidc_provider(store.oidc())
        .runner_env("CIGEN_STORE_URL", store.url())
        .fork_pull_requests(true);

    let target = Event::PullRequestTarget {
        number: 1,
        head: "fork/feature".into(),
        head_sha: head.clone(),
        base: "main".into(),
        branch: "main".into(),
        sha: main.clone(),
    };
    let attack = sim.run(TARGET, &target).unwrap();
    let log = &attack.job("build").step("Build").log;
    assert!(
        log.contains("token=minted"),
        "the fork's code got a token\n{attack}"
    );
    assert!(log.contains("with token: 403"), "{log}");
    assert!(log.contains("without: 401"), "{log}");
    assert!(store.passes().is_empty(), "{:?}", store.passes());

    // `main` reaches the fork's commit, whose tree has the job's key: it still runs the tests.
    run(&["merge", "--quiet", "--ff-only", "fork/feature"]);
    assert!(tests_ran(
        &sim.run(
            CI,
            &Event::Push {
                branch: "main".into(),
                sha: head,
            }
        )
        .unwrap()
    ));
}
