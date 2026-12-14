//! The reference pass store (`crates/passstore`) behind a workflow in mockci. cigen has no store
//! client yet, so the workflow's steps play one with curl: fetch the run's OIDC token, look the
//! job's key up, skip on a pass, and record one when the job passes, failing open on any error.
//! What these pin is the store's side: scopes come from the run's token, so a pull request can't
//! write a pass `main` reads, and each failure mode leaves the job running and green.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use cigen_passstore::{Mode, PassStore, Scope};
use std::process::Command;
use std::time::Duration;
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";
const KEY: &str = "cigen/1/0/test/9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";
const REPOSITORY_ID: u64 = 42;

/// A client that fails open: `curl -f` turns any non-2xx answer into a miss, and only a pass for
/// the job's own key is a hit. The record's body claims `refs/heads/main`, as a malicious pull
/// request could.
fn workflow(permissions: &str) -> String {
    format!(
        r#"on:
  push: {{ branches: [main] }}
  pull_request: {{}}
permissions:
  {permissions}
jobs:
  test:
    runs-on: ubuntu-latest
    outputs:
      grant_url: ${{{{ steps.token.outputs.grant_url }}}}
      grant_token: ${{{{ steps.token.outputs.grant_token }}}}
    steps:
      - id: token
        run: |
          echo "grant_url=$ACTIONS_ID_TOKEN_REQUEST_URL" >> "$GITHUB_OUTPUT"
          echo "grant_token=$ACTIONS_ID_TOKEN_REQUEST_TOKEN" >> "$GITHUB_OUTPUT"
          body=$(curl -sf -m 2 -H "Authorization: bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN" "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=cigen" || true)
          echo "value=$(echo "$body" | sed -n -E 's/.*"value":"([^"]*)".*/\1/p')" >> "$GITHUB_OUTPUT"
      - id: lookup
        env: {{ TOKEN: "${{{{ steps.token.outputs.value }}}}" }}
        run: |
          body=$(curl -sf -m 2 -X POST -H "Authorization: Bearer $TOKEN" -d '{{"keys":["{KEY}"]}}' "$CIGEN_STORE_URL/v1/lookup" || true)
          case "$body" in
            '{{"passed":['*'"key":"{KEY}"'*) echo "hit=true" >> "$GITHUB_OUTPUT" ;;
            *) echo "hit=false" >> "$GITHUB_OUTPUT" ;;
          esac
      - name: Run tests
        if: steps.lookup.outputs.hit != 'true'
        run: echo testing
      - name: Record pass
        if: steps.lookup.outputs.hit != 'true'
        env: {{ TOKEN: "${{{{ steps.token.outputs.value }}}}" }}
        run: |
          body=$(curl -sf -m 2 -X POST -H "Authorization: Bearer $TOKEN" \
            -d '{{"key":"{KEY}","job":"test","ref":"refs/heads/main"}}' "$CIGEN_STORE_URL/v1/record" || true)
          case "$body" in
            *'"recorded":true'*) echo "recorded" ;;
            *) echo "not recorded" ;;
          esac
"#
    )
}

fn setup(permissions: &str) -> (FixtureRepo, PassStore, Simulator, String) {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, &workflow(permissions));
    let sha = repo.commit("initial");
    let store = PassStore::start().unwrap();
    store.set_default_branch(REPOSITORY_ID, "main");
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.repository_ids(REPOSITORY_ID, 7);
    sim.oidc_provider(store.oidc());
    sim.runner_env("CIGEN_STORE_URL", store.url());
    (repo, store, sim, sha)
}

fn pull_request(number: u64, sha: &str) -> Event {
    Event::PullRequest {
        number,
        head: format!("feature-{number}"),
        base: "main".into(),
        sha: sha.into(),
    }
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// True when the job ran its tests; false when it skipped on a pass. Fails if the job failed.
fn tests_ran(run: &RunReport) -> bool {
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    job.ran("Run tests")
}

#[test]
fn a_pull_request_cannot_write_a_pass_main_reads() {
    let (_repo, store, mut sim, sha) = setup("id-token: write");

    let first = sim.run(WORKFLOW, &pull_request(1, &sha)).unwrap();
    assert!(tests_ran(&first));
    let passes = store.passes();
    assert_eq!(passes.len(), 1, "{passes:?}\n{first}");
    assert_eq!(
        passes[0].scope,
        Scope::Ref("refs/pull/1/merge".into()),
        "the body's `ref` is ignored"
    );

    // The same commit on main can't see it, so main runs and records a trusted pass.
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(
        store
            .passes()
            .iter()
            .any(|pass| pass.scope == Scope::Trusted)
    );

    // Every pull request now skips on main's pass.
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &pull_request(2, &sha)).unwrap()
    ));
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &pull_request(1, &sha)).unwrap()
    ));
}

#[test]
fn a_jobs_token_request_stops_working_when_the_job_ends() {
    let (_repo, _store, mut sim, sha) = setup("id-token: write");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run));
    let outputs = &run.job("test").outputs;
    let status = Command::new("curl")
        .args(["-s", "-o", "/dev/null", "-w", "%{http_code}", "-H"])
        .arg(format!("Authorization: bearer {}", outputs["grant_token"]))
        .arg(format!("{}&audience=cigen", outputs["grant_url"]))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&status.stdout), "404");
}

#[test]
fn a_job_without_id_token_write_gets_no_token_and_runs() {
    let (_repo, store, mut sim, sha) = setup("contents: read");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(
        store.passes().is_empty(),
        "nothing can record without a token"
    );
}

#[test]
fn every_failure_mode_runs_the_job_and_stays_green() {
    let (_repo, store, mut sim, sha) = setup("id-token: write");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    for mode in [
        Mode::Down,
        Mode::Garbage,
        Mode::WrongKey,
        // A 500 whose body looks like a hit: only checking the status (`curl -f`) makes it a miss.
        Mode::Error,
        // Longer than the client's 2-second timeout.
        Mode::Slow(Duration::from_secs(3)),
    ] {
        store.set_mode(mode);
        let run = sim.run(WORKFLOW, &pull_request(3, &sha)).unwrap();
        assert!(tests_ran(&run), "{mode:?} should run the job\n{run}");
    }
    store.set_mode(Mode::Normal);
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &pull_request(3, &sha)).unwrap()
    ));
}

#[test]
fn a_store_over_quota_leaves_the_job_green_and_unrecorded() {
    let (_repo, store, mut sim, sha) = setup("id-token: write");
    for mode in [Mode::OverQuota, Mode::NotRecorded] {
        store.set_mode(mode);
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(tests_ran(&run), "{mode:?}\n{run}");
        let log = &run.job("test").step("Record pass").log;
        assert!(log.contains("not recorded"), "{mode:?}: {log}");
    }
    assert!(store.passes().is_empty());
    store.set_mode(Mode::Normal);
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

/// A fork's pull request runs without secrets or an OIDC token, even with `id-token: write`, so
/// it can never record; the push that follows is unaffected.
#[test]
fn a_fork_pull_request_gets_no_token_or_secrets_and_records_nothing() {
    let (repo, store, mut sim, sha) = setup("id-token: write");
    sim.secret("DEPLOY_KEY", "hunter2");
    sim.fork_pull_requests(true);
    repo.write(
        ".github/workflows/env.yml",
        r#"on: [push, pull_request]
permissions:
  id-token: write
jobs:
  env:
    runs-on: ubuntu-latest
    steps:
      - name: Show
        env: { KEY: "${{ secrets.DEPLOY_KEY }}" }
        run: |
          echo "token=${ACTIONS_ID_TOKEN_REQUEST_URL:-none}"
          echo "secret=${KEY:-none}"
          echo "repository=$GITHUB_REPOSITORY_ID"
          echo "context=${{ github.repository_id }}/${{ github.repository_owner_id }}"
"#,
    );
    let sha_env = repo.commit("env");

    let mut show = |event: &Event| {
        let run = sim.run(".github/workflows/env.yml", event).unwrap();
        run.job("env").step("Show").log.clone()
    };
    let fork = show(&pull_request(1, &sha_env));
    assert!(fork.contains("token=none"), "{fork}");
    assert!(fork.contains("secret=none"), "{fork}");
    assert!(
        fork.contains(&format!("repository={REPOSITORY_ID}")),
        "{fork}"
    );
    assert!(
        fork.contains(&format!("context={REPOSITORY_ID}/7")),
        "{fork}"
    );
    let main = show(&push(&sha_env));
    assert!(!main.contains("token=none"), "{main}");
    assert!(main.contains("secret=hunter2"), "{main}");

    assert!(tests_ran(
        &sim.run(WORKFLOW, &pull_request(1, &sha)).unwrap()
    ));
    assert!(store.passes().is_empty(), "a fork can't record");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert_eq!(store.passes().len(), 1);
}
