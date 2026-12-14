//! Under a merge queue (`main` after the queue) a `skip: planner` workflow's planned job costs a
//! little more than without one (#490): the gate's record step writes the passes list, and the
//! plan reads the hashes from a file rather than a `--hash` line a job. The gate records every job
//! in one step, each save reading its hash from that step. The default `on:` includes
//! `merge_group`, so every user pays what it costs. A workflow over
//! GitHub's limit is refused loudly, and nothing is written, never a truncated or partial one.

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

/// The bytes one more planned job adds to the workflow, with `on` as in [`generate`].
fn per_job(on: &str) -> usize {
    let size = |jobs| generate(jobs, on).1.expect("written");
    size(3) - size(2)
}

/// About 3,040 bytes a planned job with a queue and 2,853 without one (3,134 and 2,919 before the
/// plan named its outputs by each job's key), where the gate's record step a job once cost 3,513
/// and 3,567, and `main` after the queue first cost 4,049. The queue
/// adds the plan's hash and the merge group's record to each job's line in the gate. `runner_speedups`
/// adds about 160 of them.
#[test]
fn a_planned_job_costs_little_more_under_a_merge_queue() {
    let with_queue = per_job("");
    let without = per_job(WITHOUT_QUEUE);
    assert!(with_queue <= 3_060, "{with_queue} bytes a job with a queue");
    assert!(without <= 2_870, "{without} bytes a job without a queue");
    assert!(
        with_queue <= without + 250,
        "{with_queue} bytes a job with a queue, {without} without"
    );
}

/// 174 planned jobs fit without a queue and 163 with one; one more is refused and nothing is
/// written.
#[test]
fn a_planner_workflow_over_the_limit_is_refused_and_not_written() {
    for (jobs, on) in [(174, WITHOUT_QUEUE), (163, "")] {
        let (output, written) = generate(jobs, on);
        assert!(output.status.success(), "{jobs}: {output:?}");
        assert!(written.is_some_and(|bytes| bytes <= cigen::workflow_size::LIMIT));
    }
    for (jobs, on) in [(175, WITHOUT_QUEUE), (164, "")] {
        let (output, written) = generate(jobs, on);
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
