//! `actions/download-artifact` in mockci as the real action behaves: with a `github-token` it
//! reads the run `run-id` names (the current one when left out) through the Actions API, so the
//! token must read Actions and an empty `run-id` fails; without one it reads the current run,
//! and a `run-id` naming another run is a config error. Also what a job knows of its repository.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// A merge group uploads `cigen-passes-1` ("group"); a push uploads its own ("mine") and then
/// downloads with `WITH`.
const CI: &str = r#"on: [push, merge_group]
jobs:
  gate:
    if: github.event_name == 'merge_group'
    runs-on: ubuntu-latest
    steps:
      - run: mkdir -p out && echo group > out/passes.txt
      - uses: actions/upload-artifact@v4
        with: { name: cigen-passes-1, path: out/passes.txt }
  mine:
    if: github.event_name == 'push'
    runs-on: ubuntu-latest
    steps:
      - run: mkdir -p out && echo mine > out/passes.txt
      - uses: actions/upload-artifact@v4
        with: { name: cigen-passes-1, path: out/passes.txt }
  ask:
    needs: mine
    runs-on: ubuntu-latest
    PERMISSIONS
    steps:
      - name: Download
        continue-on-error: true
        uses: actions/download-artifact@v4
        with:
          name: cigen-passes-1
          path: got
WITH
      - name: Show
        run: cat got/passes.txt 2>/dev/null || echo 'nothing downloaded'
"#;

const READ: &str = "permissions: { actions: read }";
const NO_ACTIONS: &str = "permissions: { contents: read }";

fn fixture(permissions: &str, with: &str) -> (FixtureRepo, Simulator, String) {
    let repo = FixtureRepo::new();
    let with: String = with
        .lines()
        .map(|line| format!("          {line}\n"))
        .collect();
    repo.write(
        WORKFLOW,
        &CI.replace("PERMISSIONS", permissions)
            .replace("WITH\n", &with),
    );
    let sha = repo.commit("initial");
    let sim = Simulator::new(repo.path()).unwrap();
    (repo, sim, sha)
}

fn group(sim: &mut Simulator, sha: &str) -> RunReport {
    let event = Event::MergeGroup {
        number: 7,
        base: "main".into(),
        sha: sha.into(),
    };
    let group = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(group.conclusion, Outcome::Success, "{group}");
    sim.var("GROUP_RUN", &group.run_id.to_string());
    group
}

fn run_push(sim: &mut Simulator, sha: &str) -> anyhow::Result<RunReport> {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    sim.run(WORKFLOW, &event)
}

fn shown(push: &RunReport) -> String {
    push.job("ask").step("Show").log.trim().to_string()
}

#[test]
fn a_token_that_reads_actions_downloads_another_runs_artifact() {
    let with = "run-id: '${{ vars.GROUP_RUN }}'\ngithub-token: '${{ github.token }}'";
    let (_repo, mut sim, sha) = fixture(READ, with);
    group(&mut sim, &sha);
    let push = run_push(&mut sim, &sha).unwrap();
    assert_eq!(shown(&push), "group", "{push}");

    // Without `actions: read`: refused, as GitHub answers.
    let (_repo, mut sim, sha) = fixture(NO_ACTIONS, with);
    group(&mut sim, &sha);
    let push = run_push(&mut sim, &sha).unwrap();
    let download = push.job("ask").step("Download");
    assert_eq!(download.outcome, Outcome::Failure, "{push}");
    assert!(
        download
            .log
            .contains("Resource not accessible by integration")
    );
    assert_eq!(shown(&push), "nothing downloaded");
}

/// An empty `run-id` with a token fails as the action's `parseInt` does: never the current
/// run's artifact of that name (P6).
#[test]
fn an_empty_run_id_with_a_token_fails() {
    let with = "run-id: '${{ vars.NO_RUN }}'\ngithub-token: '${{ github.token }}'";
    let (_repo, mut sim, sha) = fixture(READ, with);
    group(&mut sim, &sha);
    let push = run_push(&mut sim, &sha).unwrap();
    let download = push.job("ask").step("Download");
    assert_eq!(download.outcome, Outcome::Failure, "{push}");
    assert!(download.log.contains("isn't a run id"), "{}", download.log);
    assert_eq!(shown(&push), "nothing downloaded");
}

/// A token without `run-id` still goes through the API for the current run, so it needs
/// `actions: read` (P7).
#[test]
fn a_token_without_a_run_id_needs_actions_read() {
    let with = "github-token: '${{ github.token }}'";
    let (_repo, mut sim, sha) = fixture(NO_ACTIONS, with);
    let push_run = run_push(&mut sim, &sha).unwrap();
    let download = push_run.job("ask").step("Download");
    assert_eq!(download.outcome, Outcome::Failure, "{push_run}");
    assert!(
        download
            .log
            .contains("Resource not accessible by integration")
    );

    let (_repo, mut sim, sha) = fixture(READ, with);
    let push_run = run_push(&mut sim, &sha).unwrap();
    assert_eq!(shown(&push_run), "mine", "{push_run}");
}

/// Without a token the action ignores `run-id` and reads the current run, so naming another
/// run that way is a config error in mockci, not a quiet read of the wrong run (P8).
#[test]
fn a_run_id_without_a_token_is_an_error() {
    let with = "run-id: '${{ vars.GROUP_RUN }}'";
    let (_repo, mut sim, sha) = fixture(READ, with);
    group(&mut sim, &sha);
    let error = format!("{:#}", run_push(&mut sim, &sha).unwrap_err());
    assert!(
        error.contains("ignores `run-id:") && error.contains("without a `github-token`"),
        "{error}"
    );

    // Without either, the current run's own artifact.
    let (_repo, mut sim, sha) = fixture(NO_ACTIONS, "");
    let push = run_push(&mut sim, &sha).unwrap();
    assert_eq!(shown(&push), "mine", "{push}");
}

/// An expired artifact is gone, as after its retention.
#[test]
fn an_expired_artifact_is_not_found() {
    let with = "run-id: '${{ vars.GROUP_RUN }}'\ngithub-token: '${{ github.token }}'";
    let (_repo, mut sim, sha) = fixture(READ, with);
    let group = group(&mut sim, &sha);
    sim.expire_artifacts(group.run_id).unwrap();
    let push = run_push(&mut sim, &sha).unwrap();
    let download = push.job("ask").step("Download");
    assert_eq!(download.outcome, Outcome::Failure, "{push}");
    assert!(
        download
            .log
            .contains("Artifact not found for name: cigen-passes-1")
    );
}

/// What a job reads to name its own repository and workflow, as variables and as `github.*`.
#[test]
fn a_job_knows_its_repository_and_workflow_ref() {
    let config = "on: [push, pull_request]\njobs:\n  show:\n    runs-on: ubuntu-latest\n    steps:\n      \
                  - name: Show\n        run: echo \"$GITHUB_REPOSITORY $GITHUB_REPOSITORY_OWNER $GITHUB_WORKFLOW_REF\"\n      \
                  - name: Context\n        run: echo \"${{ github.repository_owner }} ${{ github.workflow_ref }} [${{ github.api_url }}]\"\n";
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, config);
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let push = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha: sha.clone(),
            },
        )
        .unwrap();
    let workflow_ref = "mockci/repo/.github/workflows/ci.yml@refs/heads/main";
    assert_eq!(
        push.job("show").step("Show").log.trim(),
        format!("mockci/repo mockci {workflow_ref}"),
        "{push}"
    );
    let context = push.job("show").step("Context").log.clone();
    assert!(
        context.contains(&format!("mockci {workflow_ref} [http://127.0.0.1:")),
        "{context}"
    );
    let pull = sim
        .run(
            WORKFLOW,
            &Event::PullRequest {
                number: 3,
                head: "feature".into(),
                base: "main".into(),
                sha,
            },
        )
        .unwrap();
    assert_eq!(
        pull.job("show").step("Show").log.trim(),
        "mockci/repo mockci mockci/repo/.github/workflows/ci.yml@refs/pull/3/merge",
        "{pull}"
    );
}
