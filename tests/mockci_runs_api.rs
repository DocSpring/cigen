//! mockci's fake of GitHub's list-workflow-runs endpoint: what a planner on `main` sees of the
//! merge group that tested its commit, as strict as GitHub or stricter. Downloads from another
//! run, and what a job knows of its repository, are in `mockci_download_run.rs`.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator, TokenDefault};
use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// A merge group runs; a push lists runs of `vars.FILE` (`ci.yml`) with `vars.QUERY`, saving
/// the headers, then follows the `Link` header's `next`.
const CI: &str = r#"on: [push, merge_group, pull_request]
jobs:
  gate:
    if: github.event_name == 'merge_group'
    runs-on: ubuntu-latest
    steps:
      - run: echo tested
  ask:
    if: github.event_name == 'push'
    runs-on: ubuntu-latest
    PERMISSIONS
    steps:
      - name: List
        env: { TOKEN: '${{ github.token }}', FILE: "${{ vars.FILE || 'ci.yml' }}", QUERY: '${{ vars.QUERY }}' }
        run: |
          curl -sS -D headers.txt -o body.json -H "Authorization: Bearer $TOKEN" "$GITHUB_API_URL/repos/mockci/repo/actions/workflows/$FILE/runs?$QUERY"
          cat headers.txt body.json
      - name: Follow
        env: { TOKEN: '${{ github.token }}' }
        run: |
          next=$(tr -d '\r' < headers.txt | sed -n 's/.*<\([^>]*\)>; rel="next".*/\1/p')
          if [ -n "$next" ]; then curl -sS -i -H "Authorization: Bearer $TOKEN" "$next"; else echo 'no next'; fi
"#;

const READ: &str = "permissions: { actions: read }";

fn fixture(permissions: &str) -> (FixtureRepo, Simulator, String) {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, &CI.replace("PERMISSIONS", permissions));
    let sha = repo.commit("initial");
    let sim = Simulator::new(repo.path()).unwrap();
    (repo, sim, sha)
}

fn merge_group(number: u64, sha: &str) -> Event {
    Event::MergeGroup {
        number,
        base: "main".into(),
        sha: sha.into(),
    }
}

fn push_event(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// Runs a merge group for `sha`, then the push of `sha` that lists runs with `query`.
fn group_then_push(sim: &mut Simulator, sha: &str, query: &str) -> (RunReport, RunReport) {
    let group = sim.run(WORKFLOW, &merge_group(7, sha)).unwrap();
    assert_eq!(group.conclusion, Outcome::Success, "{group}");
    sim.var("QUERY", query);
    let push = sim.run(WORKFLOW, &push_event(sha)).unwrap();
    (group, push)
}

/// A step's status line, `Link` header and JSON body.
fn answer(push: &RunReport, step: &str) -> (String, Option<String>, Value) {
    let log = push.job("ask").step(step).log.clone();
    let status = log.lines().next().unwrap_or_default().to_string();
    let link = log
        .lines()
        .find_map(|line| line.strip_prefix("Link: "))
        .map(|link| link.trim().to_string());
    let body = log.split("\r\n\r\n").nth(1).unwrap_or("null");
    let body = serde_json::from_str(body.trim()).unwrap_or(Value::Null);
    (status, link, body)
}

fn query(sha: &str) -> String {
    format!("event=merge_group&head_sha={sha}")
}

#[test]
fn a_push_lists_the_merge_group_run_of_its_commit() {
    let (repo, mut sim, sha) = fixture(READ);
    // A merge group for another commit is never listed for this one.
    repo.write("other.txt", "x\n");
    let other = repo.commit("other");
    sim.run(WORKFLOW, &merge_group(8, &other)).unwrap();
    let (group, push) = group_then_push(&mut sim, &sha, &query(&sha));
    let (status, link, body) = answer(&push, "List");
    assert!(status.contains("200"), "{status}");
    assert_eq!(link, None);
    assert_eq!(body["total_count"], 1, "{body}");
    let run = &body["workflow_runs"][0];
    assert_eq!(run["id"], group.run_id, "{run}");
    assert_eq!(run["run_number"], group.run_id);
    assert_eq!(run["event"], "merge_group");
    assert_eq!(run["head_sha"], sha.as_str());
    assert_eq!(run["path"], WORKFLOW);
    assert_eq!(run["status"], "completed");
    assert_eq!(run["conclusion"], "success");
    assert_eq!(run["run_attempt"], 1);
    assert_eq!(run["pull_requests"], serde_json::json!([]));
    assert!(run["workflow_id"].as_u64().is_some(), "{run}");
    assert!(
        run["created_at"]
            .as_str()
            .is_some_and(|at| at.ends_with('Z'))
    );
    assert_eq!(run["repository"]["id"], 1001);
    assert_eq!(run["head_repository"]["id"], 1001);
}

/// Without filters, the push's own run is listed too, still in progress, newest first.
#[test]
fn the_running_push_is_listed_in_progress_and_first() {
    let (_repo, mut sim, sha) = fixture(READ);
    let (group, push) = group_then_push(&mut sim, &sha, "per_page=100");
    let (_, _, body) = answer(&push, "List");
    let runs = body["workflow_runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2, "{body}");
    assert_eq!(runs[0]["id"], push.run_id);
    assert_eq!(runs[0]["status"], "in_progress");
    assert_eq!(runs[0]["conclusion"], Value::Null);
    assert_eq!(runs[1]["id"], group.run_id);
}

/// GitHub's restricted default (no `permissions` block) has no `actions: read`: 403. The
/// permissive setting is a knob; a block without `actions` is a 403 under either.
#[test]
fn a_token_without_actions_read_is_refused() {
    for (permissions, default, status) in [
        ("", None, "403"),
        ("", Some(TokenDefault::Permissive), "200"),
        (
            "permissions: { contents: read }",
            Some(TokenDefault::Permissive),
            "403",
        ),
    ] {
        let (_repo, mut sim, sha) = fixture(permissions);
        if let Some(default) = default {
            sim.default_token_permissions(default);
        }
        let (_, push) = group_then_push(&mut sim, &sha, &query(&sha));
        let (line, _, body) = answer(&push, "List");
        assert!(line.contains(status), "{permissions} {default:?}: {line}");
        if status == "403" {
            assert_eq!(body["message"], "Resource not accessible by integration");
        }
    }
}

/// A filter mockci doesn't apply is refused, never ignored; so is a repeated one.
#[test]
fn an_unmodelled_filter_is_refused() {
    for (query, says) in [
        (
            "status=success",
            "doesn't model the `status` query parameter",
        ),
        (
            "branch=main&event=push",
            "doesn't model the `branch` query parameter",
        ),
        ("event=push&event=merge_group", "`event` is given twice"),
    ] {
        let (_repo, mut sim, sha) = fixture(READ);
        let (_, push) = group_then_push(&mut sim, &sha, query);
        let (status, _, body) = answer(&push, "List");
        assert!(status.contains("400"), "{query}: {status}");
        assert!(body["message"].as_str().unwrap().contains(says), "{body}");
    }
}

/// The `Link` header keeps every filter, in absolute URLs, with `last`; following `next` lists
/// only runs the filters select.
#[test]
fn the_next_page_keeps_the_filters() {
    let (_repo, mut sim, sha) = fixture(READ);
    sim.run(WORKFLOW, &merge_group(6, &sha)).unwrap();
    let paged = format!("{}&per_page=1", query(&sha));
    let (group, push) = group_then_push(&mut sim, &sha, &paged);
    let (_, link, body) = answer(&push, "List");
    assert_eq!(body["total_count"], 2, "{body}");
    assert_eq!(body["workflow_runs"][0]["id"], group.run_id);
    let link = link.unwrap();
    assert!(
        link.contains("rel=\"next\"") && link.contains("rel=\"last\""),
        "{link}"
    );
    assert!(
        link.contains("/repositories/1001/actions/workflows/ci.yml/runs?"),
        "{link}"
    );
    assert!(link.contains(&format!("head_sha={sha}")) && link.contains("event=merge_group"));
    assert!(link.starts_with("<http://127.0.0.1:"), "{link}");
    let (status, link, body) = answer(&push, "Follow");
    assert!(status.contains("200"), "{status}");
    let runs = body["workflow_runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "{body}");
    assert_eq!(runs[0]["event"], "merge_group");
    assert_eq!(runs[0]["head_sha"], sha.as_str());
    assert_ne!(runs[0]["id"], group.run_id);
    let link = link.unwrap();
    assert!(
        link.contains("rel=\"prev\"") && link.contains("rel=\"first\""),
        "{link}"
    );
    assert!(!link.contains("rel=\"next\""), "{link}");
}

/// An unknown workflow file is 404, as on GitHub; a workflow's numeric id works like its file.
#[test]
fn an_unknown_workflow_is_not_found_and_ids_work() {
    let (_repo, mut sim, sha) = fixture(READ);
    sim.var("FILE", "nope.yml");
    let (_, push) = group_then_push(&mut sim, &sha, &query(&sha));
    let (status, _, _) = answer(&push, "List");
    assert!(status.contains("404"), "{status}");

    let (_repo, mut sim, sha) = fixture(READ);
    let (group, first) = group_then_push(&mut sim, &sha, &query(&sha));
    let (_, _, body) = answer(&first, "List");
    let id = body["workflow_runs"][0]["workflow_id"].to_string();
    sim.var("FILE", &id);
    let again = sim.run(WORKFLOW, &push_event(&sha)).unwrap();
    let (status, _, body) = answer(&again, "List");
    assert!(status.contains("200"), "{status}");
    assert_eq!(body["workflow_runs"][0]["id"], group.run_id, "{body}");
}

/// A run being re-run lists as in progress with no conclusion, at its new attempt.
#[test]
fn a_run_being_rerun_is_in_progress() {
    let (_repo, mut sim, sha) = fixture(READ);
    sim.var("QUERY", "event=push");
    let first = sim.run(WORKFLOW, &push_event(&sha)).unwrap();
    assert_eq!(first.conclusion, Outcome::Success, "{first}");
    let rerun = sim.rerun_all(&first).unwrap();
    let (_, _, body) = answer(&rerun, "List");
    let run = &body["workflow_runs"][0];
    assert_eq!(run["id"], first.run_id, "{body}");
    assert_eq!(run["status"], "in_progress");
    assert_eq!(run["conclusion"], Value::Null);
    assert_eq!(run["run_attempt"], 2);
}

/// A fork's pull request lists the fork as its run's `head_repository`.
#[test]
fn a_forks_run_names_the_fork_as_its_head() {
    let (_repo, mut sim, sha) = fixture(READ);
    sim.fork_pull_requests(true);
    let event = Event::PullRequest {
        number: 4,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.clone(),
    };
    sim.run(WORKFLOW, &event).unwrap();
    sim.var("QUERY", "event=pull_request");
    let push = sim.run(WORKFLOW, &push_event(&sha)).unwrap();
    let (_, _, body) = answer(&push, "List");
    let run = &body["workflow_runs"][0];
    assert_eq!(run["repository"]["full_name"], "mockci/repo", "{body}");
    assert_eq!(run["head_repository"]["full_name"], "mockci-fork/repo");
    assert_ne!(run["head_repository"]["id"], 1001);
}

#[test]
fn tests_can_fail_the_api_page_it_and_add_runs() {
    let (_repo, mut sim, sha) = fixture(READ);
    sim.api_status(Some(502));
    let (_, push) = group_then_push(&mut sim, &sha, &query(&sha));
    assert!(answer(&push, "List").0.contains("502"), "{push}");

    // A run object for a client's defensive checks, listed beside the record's, a page at a time.
    let (_repo, mut sim, sha) = fixture(READ);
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
    let (_, push) = group_then_push(&mut sim, &sha, &query(&sha));
    let (_, link, body) = answer(&push, "List");
    assert_eq!(body["total_count"], 2, "{body}");
    assert_eq!(body["workflow_runs"].as_array().unwrap().len(), 1);
    assert_eq!(body["workflow_runs"][0]["repository"]["id"], 4242);
    assert!(link.is_some_and(|link| link.contains("page=2")));

    // A run listed as still in progress has no conclusion.
    let (_repo, mut sim, sha) = fixture(READ);
    let (group, _) = group_then_push(&mut sim, &sha, &query(&sha));
    sim.api_in_progress(group.run_id);
    let push = sim.run(WORKFLOW, &push_event(&sha)).unwrap();
    let (_, _, body) = answer(&push, "List");
    assert_eq!(body["workflow_runs"][0]["status"], "in_progress", "{body}");
    assert_eq!(body["workflow_runs"][0]["conclusion"], Value::Null);
}
