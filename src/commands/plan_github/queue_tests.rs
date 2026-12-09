//! Which merge group run may stand for `main`'s commit, and the passes file's form.
use super::*;
use serde_json::json;

fn wanted() -> Wanted {
    Wanted {
        repository: "acme/app".into(),
        repository_id: 42,
        sha: "abc123".into(),
        path: ".github/workflows/ci.yml".into(),
    }
}

/// A run that counts; each test changes one field.
fn run(id: u64) -> Value {
    json!({
        "id": id,
        "path": ".github/workflows/ci.yml",
        "event": "merge_group",
        "head_sha": "abc123",
        "status": "completed",
        "conclusion": "success",
        "run_attempt": 1,
        "repository": { "id": 42 },
        "head_repository": { "id": 42 },
    })
}

fn with(id: u64, change: impl FnOnce(&mut Value)) -> Value {
    let mut run = run(id);
    change(&mut run);
    run
}

#[test]
fn a_successful_merge_group_run_of_this_commit_counts() {
    assert_eq!(
        choose(&[run(7)], &wanted()),
        Some(Found {
            run_id: 7,
            artifact: "cigen-passes-1".into()
        })
    );
}

/// A merge group whose head is another commit (a later group, built on this one) never stands
/// for this one.
#[test]
fn a_run_of_another_commit_never_counts() {
    let other = with(7, |run| run["head_sha"] = json!("abc1234"));
    assert_eq!(choose(&[other], &wanted()), None);
    let missing = with(7, |run| run["head_sha"] = Value::Null);
    assert_eq!(choose(&[missing], &wanted()), None);
}

/// Anything but a completed `success`: failed, cancelled, skipped, timed out, still running.
#[test]
fn a_run_that_didnt_conclude_success_never_counts() {
    for conclusion in [
        json!("failure"),
        json!("cancelled"),
        json!("skipped"),
        json!("timed_out"),
        json!("action_required"),
        json!("neutral"),
        json!("startup_failure"),
        Value::Null,
    ] {
        let concluded = with(7, |run| run["conclusion"] = conclusion.clone());
        assert_eq!(choose(&[concluded], &wanted()), None, "{conclusion}");
    }
    let running = with(7, |run| {
        run["status"] = json!("in_progress");
        run["conclusion"] = Value::Null;
    });
    assert_eq!(choose(&[running], &wanted()), None);
    // Even a run listed with a conclusion while it isn't completed.
    let odd = with(7, |run| run["status"] = json!("in_progress"));
    assert_eq!(choose(&[odd], &wanted()), None);
}

/// Another repository's queue (a fork's), for the same commit and the same workflow path, never
/// counts: neither the run's repository nor its head's may differ.
#[test]
fn a_run_from_another_repository_never_counts() {
    let foreign = with(7, |run| {
        run["repository"]["id"] = json!(43);
        run["head_repository"]["id"] = json!(43);
    });
    assert_eq!(choose(&[foreign], &wanted()), None);
    let fork_head = with(7, |run| run["head_repository"]["id"] = json!(43));
    assert_eq!(choose(&[fork_head], &wanted()), None);
    let no_ids = with(7, |run| {
        run["repository"] = Value::Null;
        run["head_repository"] = Value::Null;
    });
    assert_eq!(choose(&[no_ids], &wanted()), None);
}

#[test]
fn another_event_or_workflow_file_never_counts() {
    for event in [
        "push",
        "pull_request",
        "workflow_dispatch",
        "Merge_Group",
        "",
    ] {
        let other = with(7, |run| run["event"] = json!(event));
        assert_eq!(choose(&[other], &wanted()), None, "{event}");
    }
    for path in [
        ".github/workflows/release.yml",
        ".github/workflows/ci.yaml",
        "ci.yml",
    ] {
        let other = with(7, |run| run["path"] = json!(path));
        assert_eq!(choose(&[other], &wanted()), None, "{path}");
    }
}

/// Requeued: several successful runs of this commit. The newest counts, with its last
/// attempt's artifact; failed ones never do, however new.
#[test]
fn the_newest_successful_run_counts() {
    let runs = [
        run(5),
        with(9, |run| run["conclusion"] = json!("failure")),
        with(8, |run| run["run_attempt"] = json!(2)),
        run(6),
    ];
    assert_eq!(
        choose(&runs, &wanted()),
        Some(Found {
            run_id: 8,
            artifact: "cigen-passes-2".into()
        })
    );
}

#[test]
fn the_workflow_path_comes_from_its_ref() {
    let env = |name: &str| {
        match name {
            "GITHUB_REPOSITORY" => "acme/app",
            "GITHUB_REPOSITORY_ID" => "42",
            "GITHUB_SHA" => "abc123",
            "GITHUB_WORKFLOW_REF" => "acme/app/.github/workflows/ci.yml@refs/heads/main",
            _ => "",
        }
        .to_string()
    };
    assert_eq!(Wanted::from_env(env).unwrap(), wanted());
    // A reusable workflow's ref from another repository is refused, not guessed at.
    let elsewhere = |name: &str| match name {
        "GITHUB_WORKFLOW_REF" => "other/repo/.github/workflows/ci.yml@refs/heads/main".into(),
        name => env(name),
    };
    assert!(Wanted::from_env(elsewhere).is_err());
}

#[test]
fn a_passes_file_is_job_hash_lines_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("passes");
    assert!(read_passes(&path).unwrap().is_empty(), "a missing file");
    std::fs::write(&path, "build h1\ntest h2\n").unwrap();
    let passes = read_passes(&path).unwrap();
    assert_eq!(passes["build"], "h1");
    assert_eq!(passes["test"], "h2");
    for bad in [
        "build\n",
        "build h1 extra\n",
        "build  h1\n",
        "build h1\nbuild h2\n",
        "bu`ild h1\n",
        "build $(h1)\n",
    ] {
        std::fs::write(&path, bad).unwrap();
        assert!(read_passes(&path).is_err(), "{bad:?}");
    }
}

/// The newest is the highest run id, GitHub's creation order, never `created_at` (one-second
/// resolution, so requeued groups can tie or disagree).
#[test]
fn the_newest_is_the_highest_run_id_whatever_created_at_says() {
    let runs = [
        with(5, |run| run["created_at"] = json!("2026-03-01T10:00:09Z")),
        with(8, |run| run["created_at"] = json!("2026-03-01T10:00:01Z")),
    ];
    assert_eq!(choose(&runs, &wanted()).map(|found| found.run_id), Some(8));
}

/// An older run re-run to success beside newer runs still going or failed: the older counts,
/// with its latest attempt's artifact, never attempt 1's.
#[test]
fn a_rerun_counts_with_its_latest_attempts_artifact() {
    let runs = [
        with(9, |run| {
            run["status"] = json!("in_progress");
            run["conclusion"] = Value::Null;
        }),
        with(8, |run| run["conclusion"] = json!("failure")),
        with(5, |run| run["run_attempt"] = json!(3)),
    ];
    assert_eq!(
        choose(&runs, &wanted()),
        Some(Found {
            run_id: 5,
            artifact: "cigen-passes-3".into()
        })
    );
}

/// The hashes step leaves each job's hash for the plan step in the same job (#490): only the
/// `hash_<job>` outputs, read back as the passes file is.
#[test]
fn the_hashes_step_leaves_the_jobs_hashes_for_the_plan_step() {
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().to_str().unwrap();
    assert!(read_hashes_in(temp).is_empty(), "no file is no hashes");
    let outputs = [
        ("hash_build".to_string(), "h1".to_string()),
        ("node_releases_build".to_string(), "v24".to_string()),
        ("hash_test".to_string(), "h2".to_string()),
    ];
    write_hashes_in(temp, &outputs).unwrap();
    let read = read_hashes_in(temp);
    assert_eq!(
        read,
        BTreeMap::from([
            ("build".to_string(), "h1".to_string()),
            ("test".to_string(), "h2".to_string()),
        ])
    );
    // What the plan counts from the passes: only a job whose line holds that exact hash.
    let passes = dir.path().join("passes");
    std::fs::write(&passes, "build h1\ntest other\n").unwrap();
    let planned = BTreeMap::from([
        ("build".to_string(), String::new()),
        ("test".to_string(), String::new()),
    ]);
    assert_eq!(
        queued(&passes, "7", &read, &planned),
        BTreeMap::from([("build".to_string(), "7".to_string())])
    );
}
