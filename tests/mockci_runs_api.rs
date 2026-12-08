//! mockci's fake of GitHub's list-workflow-runs endpoint, and `actions/download-artifact` from
//! another run: what a planner on `main` sees of the merge group that tested its commit.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// A merge group uploads `cigen-passes-1`; a push lists the merge group's runs for its commit
/// and downloads that artifact from the run `vars.GROUP_RUN` names.
const CI: &str = r#"on: [push, merge_group]
jobs:
  gate:
    if: github.event_name == 'merge_group'
    runs-on: ubuntu-latest
    steps:
      - run: mkdir -p out && echo 'build h1' > out/passes.txt
      - uses: actions/upload-artifact@v4
        with: { name: cigen-passes-1, path: out/passes.txt }
  ask:
    if: github.event_name == 'push'
    runs-on: ubuntu-latest
    PERMISSIONS
    steps:
      - name: List
        env: { TOKEN: '${{ github.token }}', QUERY: 'QUERY_TEXT' }
        run: |
          curl -sS -i -H "Authorization: Bearer $TOKEN" "$GITHUB_API_URL/repos/mockci/repo/actions/workflows/ci.yml/runs?$QUERY"
      - name: Download
        continue-on-error: true
        uses: actions/download-artifact@v4
        with:
          name: cigen-passes-1
          path: got
          run-id: '${{ vars.GROUP_RUN }}'
          github-token: '${{ TOKEN_EXPRESSION }}'
      - name: Show
        run: cat got/passes.txt || echo 'nothing downloaded'
"#;

fn config(permissions: &str, query: &str, token: &str) -> String {
    CI.replace("PERMISSIONS", permissions)
        .replace("QUERY_TEXT", query)
        .replace("TOKEN_EXPRESSION", token)
}

fn fixture(config: &str) -> (FixtureRepo, Simulator, String) {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, config);
    let sha = repo.commit("initial");
    let sim = Simulator::new(repo.path()).unwrap();
    (repo, sim, sha)
}

/// Runs the merge group for `sha`, then the push of `sha` to `main` that names its run.
fn group_then_push(sim: &mut Simulator, sha: &str) -> (RunReport, RunReport) {
    let group = sim
        .run(
            WORKFLOW,
            &Event::MergeGroup {
                number: 7,
                base: "main".into(),
                sha: sha.into(),
            },
        )
        .unwrap();
    assert_eq!(group.conclusion, Outcome::Success, "{group}");
    sim.var("GROUP_RUN", &group.run_id.to_string());
    let push = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha: sha.into(),
            },
        )
        .unwrap();
    (group, push)
}

/// The listing's status line, `Link` header and JSON body.
fn listing(push: &RunReport) -> (String, Option<String>, Value) {
    let log = push.job("ask").step("List").log.clone();
    let status = log.lines().next().unwrap_or_default().to_string();
    let link = log
        .lines()
        .find_map(|line| line.strip_prefix("Link: "))
        .map(|link| link.trim().to_string());
    let body = log.split("\r\n\r\n").nth(1).unwrap_or("null");
    let body = serde_json::from_str(body.trim()).unwrap_or(Value::Null);
    (status, link, body)
}

const QUERY: &str = "event=merge_group&head_sha=${{ github.sha }}";

#[test]
fn a_push_lists_the_merge_group_run_of_its_commit_and_downloads_its_artifact() {
    let (repo, mut sim, sha) = fixture(&config("", QUERY, "github.token"));
    // A merge group for another commit is never listed for this one.
    repo.write("other.txt", "x\n");
    let other = repo.commit("other");
    let event = Event::MergeGroup {
        number: 8,
        base: "main".into(),
        sha: other,
    };
    assert_eq!(
        sim.run(WORKFLOW, &event).unwrap().conclusion,
        Outcome::Success
    );
    let (group, push) = group_then_push(&mut sim, &sha);
    let (status, link, body) = listing(&push);
    assert!(status.contains("200"), "{status}");
    assert_eq!(link, None);
    assert_eq!(body["total_count"], 1, "{body}");
    let run = &body["workflow_runs"][0];
    assert_eq!(run["id"], group.run_id, "{run}");
    assert_eq!(run["event"], "merge_group");
    assert_eq!(run["head_sha"], sha.as_str());
    assert_eq!(run["path"], WORKFLOW);
    assert_eq!(run["status"], "completed");
    assert_eq!(run["conclusion"], "success");
    assert_eq!(run["run_attempt"], 1);
    assert_eq!(run["repository"]["id"], 1001);
    assert_eq!(run["head_repository"]["id"], 1001);
    assert_eq!(
        push.job("ask").step("Show").log.trim(),
        "build h1",
        "{push}"
    );
}

/// Without filters, the push's own run is listed too, still in progress, newest first.
#[test]
fn the_running_push_is_listed_in_progress_and_first() {
    let (_repo, mut sim, sha) = fixture(&config("", "per_page=100", "github.token"));
    let (group, push) = group_then_push(&mut sim, &sha);
    let (_, _, body) = listing(&push);
    let runs = body["workflow_runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2, "{body}");
    assert_eq!(runs[0]["id"], push.run_id);
    assert_eq!(runs[0]["status"], "in_progress");
    assert_eq!(runs[0]["conclusion"], Value::Null);
    assert_eq!(runs[1]["id"], group.run_id);
}

/// A token without `actions: read` gets 403 from the API, and can't download another run's
/// artifact; a download without a token fails too.
#[test]
fn a_token_without_actions_read_is_refused() {
    let permissions = "permissions: { contents: read }";
    let (_repo, mut sim, sha) = fixture(&config(permissions, QUERY, "github.token"));
    let (_, push) = group_then_push(&mut sim, &sha);
    let (status, _, body) = listing(&push);
    assert!(status.contains("403"), "{status}");
    assert_eq!(body["message"], "Resource not accessible by integration");
    let download = push.job("ask").step("Download");
    assert_eq!(download.outcome, Outcome::Failure, "{push}");
    assert!(
        download
            .log
            .contains("Resource not accessible by integration"),
        "{}",
        download.log
    );

    let (_repo, mut sim, sha) = fixture(&config("", QUERY, "vars.NO_TOKEN"));
    let (_, push) = group_then_push(&mut sim, &sha);
    let download = push.job("ask").step("Download");
    assert_eq!(download.outcome, Outcome::Failure, "{push}");
    assert!(
        download.log.contains("needs a `github-token`"),
        "{}",
        download.log
    );
    assert!(
        push.job("ask")
            .step("Show")
            .log
            .contains("nothing downloaded")
    );
}

#[test]
fn tests_can_fail_the_api_page_it_and_add_runs() {
    let (_repo, mut sim, sha) = fixture(&config("", QUERY, "github.token"));
    sim.api_status(Some(502));
    let (_, push) = group_then_push(&mut sim, &sha);
    assert!(listing(&push).0.contains("502"), "{push}");

    // A run from another repository's queue, for the same commit and file, listed beside the
    // record's own, newest first, a page at a time.
    let (_repo, mut sim, sha) = fixture(&config("", QUERY, "github.token"));
    let foreign = serde_json::json!({
        "id": 999_999,
        "path": WORKFLOW,
        "event": "merge_group",
        "head_sha": sha,
        "status": "completed",
        "conclusion": "success",
        "run_attempt": 1,
        "repository": { "id": 4242, "full_name": "someone/fork" },
        "head_repository": { "id": 4242, "full_name": "someone/fork" },
    });
    sim.api_extra_run(foreign).api_page_size(1);
    let (_, push) = group_then_push(&mut sim, &sha);
    let (_, link, body) = listing(&push);
    assert_eq!(body["total_count"], 2, "{body}");
    assert_eq!(body["workflow_runs"].as_array().unwrap().len(), 1);
    assert_eq!(body["workflow_runs"][0]["repository"]["id"], 4242);
    assert!(
        link.as_deref()
            .is_some_and(|link| link.contains("page=2") && link.contains("rel=\"next\"")),
        "{link:?}"
    );

    // A run listed as still in progress has no conclusion.
    let (_repo, mut sim, sha) = fixture(&config("", QUERY, "github.token"));
    let (group, _) = group_then_push(&mut sim, &sha);
    sim.api_in_progress(group.run_id);
    let push = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha: sha.clone(),
            },
        )
        .unwrap();
    let (_, _, body) = listing(&push);
    assert_eq!(body["workflow_runs"][0]["status"], "in_progress", "{body}");
    assert_eq!(body["workflow_runs"][0]["conclusion"], Value::Null);
}

/// What a job reads to name its own repository and workflow, as GitHub sets it.
#[test]
fn a_job_knows_its_repository_and_workflow_ref() {
    let config = "on: [push, pull_request]\njobs:\n  show:\n    runs-on: ubuntu-latest\n    steps:\n      - name: Show\n        run: echo \"$GITHUB_REPOSITORY $GITHUB_REPOSITORY_OWNER $GITHUB_WORKFLOW_REF\"\n";
    let (_repo, mut sim, sha) = fixture(config);
    let push = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha: sha.clone(),
            },
        )
        .unwrap();
    assert_eq!(
        push.job("show").step("Show").log.trim(),
        "mockci/repo mockci mockci/repo/.github/workflows/ci.yml@refs/heads/main",
        "{push}"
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
