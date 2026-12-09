//! Under a merge queue a `skip: planner` workflow costs about 90 bytes more a planned job
//! (`main` after the queue: the plan's `queued_<job>` output and `--hash`, and the gate recording
//! it on `main`; each record step lists its own job, #490). The default `on:`
//! includes `merge_group`, so a config near GitHub's limit can go over it on upgrade: `cigen
//! generate` then refuses loudly and writes nothing, never a truncated or partial workflow.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen generate` of `jobs` planned jobs in one `skip: planner` workflow, with `on` as the
/// workflow's `github.on` block (empty for the default), and whether it wrote the workflow.
fn generate(jobs: usize, on: &str) -> (std::process::Output, Option<usize>) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\nworkflows:\n  ci:\n    skip: planner\n{on}"),
    );
    for index in 0..jobs {
        repo.write(
            &format!(".cigen/workflows/ci/jobs/test_{index:03}.yml"),
            &format!(
                "inputs: [\"src/part_{index:03}/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: make test PART={index:03}\n"
            ),
        );
    }
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let written = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml"))
        .ok()
        .map(|text| text.len());
    (output, written)
}

const WITHOUT_QUEUE: &str = "    github:\n      on:\n        push: {}\n        pull_request: {}\n";

/// About 3,299 bytes a planned job without a queue (153 fit, 154 don't) and 3,385 with one (148
/// fit, 149 don't): 153 jobs that generate without a queue are refused with the default `on:`.
#[test]
fn a_planner_workflow_the_queue_takes_over_the_limit_is_refused_and_not_written() {
    let (output, written) = generate(153, WITHOUT_QUEUE);
    assert!(output.status.success(), "{output:?}");
    assert!(written.is_some_and(|bytes| bytes <= cigen::workflow_size::LIMIT));

    let (output, written) = generate(148, "");
    assert!(output.status.success(), "{output:?}");
    assert!(written.is_some_and(|bytes| bytes <= cigen::workflow_size::LIMIT));

    for jobs in [149, 153] {
        let (output, written) = generate(jobs, "");
        assert!(!output.status.success(), "{output:?}");
        assert_eq!(written, None, "nothing written");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(
                "error: .cigen/workflows/ci: workflow `ci` would generate .github/workflows/ci.yml at "
            ),
            "{stderr}"
        );
        // The planned jobs, the plan job and the gate.
        assert!(stderr.contains(&format!("({} jobs)", jobs + 2)), "{stderr}");
        assert!(stderr.contains("over 512000 bytes"), "{stderr}");
        assert!(
            stderr.contains("split its jobs into more than one workflow"),
            "{stderr}"
        );
    }
}
