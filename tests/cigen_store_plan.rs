//! `cigen plan --github-decide --store-url` and `cigen record` against the reference pass store
//! (`crates/passstore`), with the environment a GitHub Actions job has. A job skips only on a
//! pass the store found for its exact key; every way the store can fail plans every job to run,
//! within the lookup's deadline. `cigen record` records only under the five recording events,
//! and a failed record still exits 0.

mod support;

use cigen_mockci::{OidcClaims, OidcProvider};
use cigen_passstore::{Mode, PassStore, Scope};
use std::path::Path;
use std::time::{Duration, Instant};

const REPOSITORY: u64 = 1;
const HASH: &str = "9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c9f2c";
const MAIN: &str = "refs/heads/main";
const PR: &str = "refs/pull/1/merge";

fn store() -> PassStore {
    let store = PassStore::start().unwrap();
    store.set_default_branch(REPOSITORY, "main");
    store
}

fn claims(event: &str, git_ref: &str) -> OidcClaims {
    OidcClaims {
        repository: "mockci/repo".into(),
        repository_id: REPOSITORY,
        repository_owner_id: 7,
        git_ref: git_ref.into(),
        event_name: event.into(),
        sha: "abc123".into(),
        job_workflow_ref: format!("mockci/repo/.github/workflows/ci.yml@{git_ref}"),
        run_id: 1,
        run_attempt: 1,
    }
}

/// `cigen` with a job's environment for this event and ref; with a token request unless
/// `token` is false. Returns the command and its `$GITHUB_OUTPUT` file.
fn job(
    store: &PassStore,
    dir: &Path,
    event: &str,
    git_ref: &str,
    token: bool,
) -> (assert_cmd::Command, std::path::PathBuf) {
    let output = dir.join(format!("output-{}", rand_suffix()));
    let mut command = support::cigen();
    command
        .current_dir(dir)
        .env("GITHUB_OUTPUT", &output)
        .env("GITHUB_EVENT_NAME", event)
        .env("GITHUB_REF", git_ref)
        .env("GITHUB_SHA", "abc123")
        .env("GITHUB_REPOSITORY_ID", REPOSITORY.to_string())
        .env_remove("ACTIONS_ID_TOKEN_REQUEST_URL")
        .env_remove("ACTIONS_ID_TOKEN_REQUEST_TOKEN")
        .env_remove("GITHUB_STEP_SUMMARY");
    if token {
        let grant = store.oidc().grant(&claims(event, git_ref));
        command
            .env("ACTIONS_ID_TOKEN_REQUEST_URL", grant.request_url)
            .env("ACTIONS_ID_TOKEN_REQUEST_TOKEN", grant.request_token);
    }
    (command, output)
}

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

/// `cigen record` for `test` at `HASH`: its stdout.
fn record(store: &PassStore, dir: &Path, event: &str, git_ref: &str) -> String {
    let (mut command, _) = job(store, dir, event, git_ref, true);
    let output = command
        .args([
            "record",
            "--store-url",
            store.url(),
            "--job",
            &format!("test={HASH}"),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "a record never fails the job: {output:?}"
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The plan for `test` (at `HASH`) and `lint` (unplannable): `(test, lint)` outputs.
fn plan(
    store: &PassStore,
    dir: &Path,
    event: &str,
    git_ref: &str,
    token: bool,
) -> (String, String) {
    let (mut command, path) = job(store, dir, event, git_ref, token);
    let output = command
        .args([
            "plan",
            "--github-decide",
            "--github-job",
            "test",
            "--github-job",
            "lint",
            "--store-url",
            store.url(),
            "--hash",
            &format!("test={HASH}"),
            "--hash",
            "lint=unplanned-1-2",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read_to_string(&path).unwrap();
    let value = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(&format!("plan_{name}=")))
            .unwrap_or_else(|| panic!("no plan_{name} in {text}"))
            .to_string()
    };
    (value("test"), value("lint"))
}

#[test]
fn a_pass_main_recorded_skips_on_main_and_on_pull_requests() {
    let store = store();
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(plan(&store, dir.path(), "push", MAIN, true).0, "run");
    let said = record(&store, dir.path(), "push", MAIN);
    assert!(
        said.contains(&format!("recorded cigen/1/0/test/{HASH}")),
        "{said}"
    );
    assert_eq!(store.passes()[0].scope, Scope::Trusted);
    assert_eq!(
        plan(&store, dir.path(), "push", MAIN, true),
        ("skip".to_string(), "run".to_string())
    );
    assert_eq!(plan(&store, dir.path(), "pull_request", PR, true).0, "skip");
}

#[test]
fn a_pull_requests_pass_never_makes_main_skip() {
    let store = store();
    let dir = tempfile::tempdir().unwrap();
    record(&store, dir.path(), "pull_request", PR);
    assert_eq!(plan(&store, dir.path(), "pull_request", PR, true).0, "skip");
    assert_eq!(plan(&store, dir.path(), "push", MAIN, true).0, "run");
}

#[test]
fn untrusted_events_and_tokenless_runs_record_nothing() {
    let store = store();
    let dir = tempfile::tempdir().unwrap();
    for event in ["issue_comment", "pull_request_target", "workflow_run"] {
        let said = record(&store, dir.path(), event, MAIN);
        assert!(said.contains("doesn't record"), "{event}: {said}");
    }
    let (mut command, _) = job(&store, dir.path(), "push", MAIN, false);
    let output = command
        .args([
            "record",
            "--store-url",
            store.url(),
            "--job",
            &format!("test={HASH}"),
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(store.passes().is_empty(), "{:?}", store.passes());
}

#[test]
fn every_way_the_store_fails_runs_every_job_and_a_failed_record_still_succeeds() {
    let store = store();
    let dir = tempfile::tempdir().unwrap();
    record(&store, dir.path(), "push", MAIN);
    for mode in [
        Mode::Down,
        Mode::Slow(Duration::from_secs(3)),
        Mode::Garbage,
        Mode::WrongKey,
        Mode::Error,
    ] {
        store.set_mode(mode);
        let start = Instant::now();
        assert_eq!(
            plan(&store, dir.path(), "push", MAIN, true).0,
            "run",
            "{mode:?}"
        );
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "{mode:?}: {:?}",
            start.elapsed()
        );
    }
    for mode in [
        Mode::Down,
        Mode::Garbage,
        Mode::Error,
        Mode::OverQuota,
        Mode::NotRecorded,
    ] {
        store.set_mode(mode);
        let said = record(&store, dir.path(), "pull_request", PR);
        assert!(said.contains("wasn't recorded"), "{mode:?}: {said}");
    }
    store.set_mode(Mode::Normal);
    assert_eq!(store.passes().len(), 1, "{:?}", store.passes());
    // A fork pull request (no token) is refused by this store: a miss, so the job runs.
    assert_eq!(plan(&store, dir.path(), "pull_request", PR, false).0, "run");
}

/// The gate passes an empty hash for every job whose result wasn't `success` (failed, cancelled,
/// or skipped by the planner): `cigen record` records only the jobs with a hash.
#[test]
fn a_job_the_gate_passes_no_hash_is_never_recorded() {
    let store = store();
    let dir = tempfile::tempdir().unwrap();
    let (mut command, _) = job(&store, dir.path(), "push", MAIN, true);
    let output = command
        .args(["record", "--store-url", store.url()])
        .args(["--job", "build=", "--job", &format!("test={HASH}")])
        .args(["--job", "lint="])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let jobs: Vec<String> = store.passes().iter().map(|pass| pass.key.clone()).collect();
    assert_eq!(jobs, [format!("cigen/1/0/test/{HASH}")], "{output:?}");
}
