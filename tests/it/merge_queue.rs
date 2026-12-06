//! A generated workflow under a GitHub merge queue, end to end in mockci. The default `on:`
//! includes `merge_group`, so the queue's required checks report. A merge group can use the
//! default branch's passes, but nothing else: GitHub runs it on its own `gh-readonly-queue/...`
//! branch, which can't read the pull request's cache scope, and whose own scope no other run
//! reads. So a job whose inputs the pull request changed runs on the pull request, again in the
//! queue, and again on the default branch after the merge. Never a false skip.

use crate::support;

use cigen_mockci::Event;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\ninput_groups:\n  app:\n    - \"src/**/*\"\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: rust:latest\ninputs: \"@app\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n")
    .write("README.md", "# fixture\n")
    .generate();
    repo
}

fn pull_request(sha: &str) -> Event {
    Event::PullRequest {
        number: 1,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.into(),
    }
}

fn merge_group(number: u64, sha: &str) -> Event {
    Event::MergeGroup {
        number,
        base: "main".into(),
        sha: sha.into(),
    }
}

#[test]
fn a_merge_group_skips_on_main_passes_only() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let base = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&base)).unwrap()));

    // A change outside the inputs: the queue skips on main's pass.
    repo.switch("feature", true);
    repo.write("README.md", "# fixture, edited\n");
    let docs_only = repo.commit("docs only");
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &pull_request(&docs_only)).unwrap()
    ));
    let run = sim.run(WORKFLOW, &merge_group(1, &docs_only)).unwrap();
    assert!(
        run.triggered,
        "the default `on:` runs on merge_group\n{run}"
    );
    assert!(!tests_ran(&run), "{run}");
    let restore = &run.job("test").cache_events[0];
    assert_eq!(restore.scope.as_deref(), Some("refs/heads/main"), "{run}");
}

#[test]
fn a_changed_job_runs_on_the_pull_request_in_the_queue_and_on_main() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let base = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&base)).unwrap()));

    repo.switch("feature", true);
    repo.write("src/test.sh", "echo feature\n");
    let changed = repo.commit("change an input");
    assert!(tests_ran(
        &sim.run(WORKFLOW, &pull_request(&changed)).unwrap()
    ));

    // The queue can't read the pull request's pass, even for the same tree.
    let queued = sim.run(WORKFLOW, &merge_group(1, &changed)).unwrap();
    assert!(tests_ran(&queued), "{queued}");
    let save = queued.job("test").cache_events.last().unwrap();
    assert_eq!(
        save.scope.as_deref(),
        Some(format!("refs/heads/gh-readonly-queue/main/pr-1-{changed}").as_str()),
        "{queued}"
    );
    // Nor another merge group's.
    assert!(tests_ran(
        &sim.run(WORKFLOW, &merge_group(2, &changed)).unwrap()
    ));

    // main moves to the tested commit and can't read the queue's pass either.
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
    // From then on, merge groups of that tree skip on main's pass.
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &merge_group(3, &changed)).unwrap()
    ));
}
