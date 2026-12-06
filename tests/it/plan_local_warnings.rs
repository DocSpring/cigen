//! When `cigen plan` run locally can't promise CI's keys, and the cases it reads differently:
//! a workflow that runs only on a schedule, a job with GitHub's own matrix, edited or deleted
//! tracked files, no git repository, and flags only a CI planner reads.

use crate::support;

use serde_json::Value as Json;
use std::collections::BTreeMap;
use support::fixture_repo::FixtureRepo;
use support::planner::fixture_with_jobs;

/// `cigen plan --format json`'s jobs by id, and its stderr.
fn plan(dir: &std::path::Path) -> (BTreeMap<String, Json>, String) {
    let output = support::cigen()
        .current_dir(dir)
        .args(["plan", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let plan: Json = serde_json::from_slice(&output.stdout).unwrap();
    let jobs = plan["workflows"][0]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| (job["id"].as_str().unwrap().to_string(), job.clone()))
        .collect();
    (jobs, String::from_utf8(output.stderr).unwrap())
}

/// A scheduled run never skips, so a schedule-only workflow's jobs all run, with no key.
#[test]
fn a_workflow_that_only_runs_on_a_schedule_runs_every_job() {
    let repo = fixture_with_jobs("", "        schedule:\n          - cron: '0 3 * * *'\n", "");
    repo.commit("fixture");
    let (jobs, _) = plan(repo.path());
    for id in ["build", "test", "docs"] {
        assert_eq!(jobs[id]["verdict"], "runs", "{id}: {}", jobs[id]);
        assert_eq!(jobs[id]["key"], Json::Null, "{id}");
        assert_eq!(
            jobs[id]["reason"],
            "the workflow runs only on `schedule`, and a scheduled run runs every job"
        );
    }
    // With another trigger too, a run may skip.
    let repo = fixture_with_jobs(
        "",
        "        schedule:\n          - cron: '0 3 * * *'\n        push:\n",
        "",
    );
    repo.commit("fixture");
    let (jobs, _) = plan(repo.path());
    assert_eq!(jobs["docs"]["verdict"], "looks_up");
}

/// Each entry of GitHub's own matrix hashes with its entry, so the job's own hash isn't shown.
#[test]
fn a_github_matrix_job_shows_no_hash() {
    let repo = fixture_with_jobs(
        "",
        "",
        "      lint:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         github:\n          strategy:\n            matrix:\n              os: [a, b]\n        \
         steps:\n          - run: { name: Lint, command: echo lint }\n",
    );
    repo.commit("fixture");
    let (jobs, _) = plan(repo.path());
    assert_eq!(jobs["lint"]["hash"], Json::Null, "{}", jobs["lint"]);
    assert_eq!(jobs["lint"]["key"], Json::Null);
    assert_eq!(jobs["lint"]["verdict"], "runs");
}

#[test]
fn edited_or_deleted_tracked_files_are_warned_about() {
    let repo = fixture_with_jobs("", "", "");
    repo.commit("fixture");
    let (_, stderr) = plan(repo.path());
    assert!(!stderr.contains("warning"), "{stderr}");

    repo.write("src/build.sh", "echo building again\n");
    let (_, stderr) = plan(repo.path());
    assert!(
        stderr.contains("warning: tracked files differ from the last commit (`src/build.sh`)"),
        "{stderr}"
    );

    std::fs::remove_file(repo.path().join("docs/build.sh")).unwrap();
    let (jobs, stderr) = plan(repo.path());
    assert!(stderr.contains("`docs/build.sh`"), "{stderr}");
    assert!(stderr.contains("may still skip in CI"), "{stderr}");
    assert_eq!(jobs["docs"]["verdict"], "runs");

    // An untracked file isn't an input.
    repo.commit("edits");
    repo.write("notes.txt", "scratch\n");
    let (_, stderr) = plan(repo.path());
    assert!(!stderr.contains("warning"), "{stderr}");
}

#[test]
fn outside_a_git_repository_the_keys_are_warned_about() {
    let dir = tempfile::tempdir().unwrap();
    let repo = fixture_with_jobs("", "", "");
    for file in [
        ".cigen/config.yml",
        "src/build.sh",
        "Cargo.toml",
        "tests/test.sh",
    ] {
        let to = dir.path().join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(repo.path().join(file), to).unwrap();
    }
    let (_, stderr) = plan(dir.path());
    assert!(
        stderr.contains("warning: this isn't a git repository"),
        "{stderr}"
    );
}

#[test]
fn flags_only_a_ci_planner_reads_are_refused_locally() {
    let repo = FixtureRepo::new();
    let fails = |args: &[&str]| {
        let output = support::cigen()
            .current_dir(repo.path())
            .arg("plan")
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    for (args, flag) in [
        (&["--hit", "build=true"][..], "--hit"),
        (&["--github-job", "build"][..], "--github-job"),
        (&["--event", "schedule"][..], "--event"),
    ] {
        let stderr = fails(args);
        assert!(
            stderr.contains(&format!(
                "`{flag}` needs `--github-hashes` or `--github-decide`"
            )),
            "{stderr}"
        );
    }
    for args in [
        &["--github-decide", "--workflow", "ci"][..],
        &["--github-hashes", "--format", "json"][..],
    ] {
        let stderr = fails(args);
        assert!(stderr.contains("cannot be used with"), "{args:?}: {stderr}");
    }
}
