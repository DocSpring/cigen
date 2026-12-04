//! The reference pass store (`crates/passstore`) behind a workflow in mockci. cigen has no store
//! client yet, so the workflow's steps play one with curl: fetch the run's OIDC token, look the
//! job's key up, skip on a pass, and record one when the job passes, failing open on any error.
//! What these pin is the store's side: scopes come from the run's token, so a pull request can't
//! write a pass `main` reads, and each failure mode leaves the job running and green.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use cigen_passstore::{Mode, PassStore};
use std::time::Duration;
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";
const KEY: &str = "cigen/1/0/test/9f2c";

/// The record's body claims `refs/heads/main`, as a malicious pull request could.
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
    steps:
      - id: token
        run: |
          body=$(curl -s -m 2 -H "Authorization: bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN" "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=cigen" || true)
          echo "value=$(echo "$body" | sed -n -E 's/.*"value":"([^"]*)".*/\1/p')" >> "$GITHUB_OUTPUT"
      - id: lookup
        env: {{ TOKEN: "${{{{ steps.token.outputs.value }}}}" }}
        run: |
          body=$(curl -s -m 2 -X POST -H "Authorization: Bearer $TOKEN" -d '{{"keys":["{KEY}"]}}' "$CIGEN_STORE_URL/v1/lookup" || true)
          case "$body" in
            *'"key":"{KEY}"'*) echo "hit=true" >> "$GITHUB_OUTPUT" ;;
            *) echo "hit=false" >> "$GITHUB_OUTPUT" ;;
          esac
      - name: Run tests
        if: steps.lookup.outputs.hit != 'true'
        run: echo testing
      - name: Record pass
        if: steps.lookup.outputs.hit != 'true'
        env: {{ TOKEN: "${{{{ steps.token.outputs.value }}}}" }}
        run: |
          curl -s -m 2 -o /dev/null -w 'record: %{{http_code}}\n' -X POST -H "Authorization: Bearer $TOKEN" \
            -d '{{"key":"{KEY}","job":"test","ref":"refs/heads/main"}}' "$CIGEN_STORE_URL/v1/record" || echo "not recorded"
"#
    )
}

fn setup(permissions: &str) -> (FixtureRepo, PassStore, Simulator, String) {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, &workflow(permissions));
    let sha = repo.commit("initial");
    let store = PassStore::start().unwrap();
    let mut sim = Simulator::new(repo.path()).unwrap();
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
        passes[0].scope, "refs/pull/1/merge",
        "the body's `ref` is ignored"
    );

    // The same commit on main can't see it, so main runs and records a trusted pass.
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(store.passes().iter().any(|pass| pass.scope == "trusted"));

    // Every pull request now skips on main's pass.
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &pull_request(2, &sha)).unwrap()
    ));
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &pull_request(1, &sha)).unwrap()
    ));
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
