//! A generated workflow under triggers that run on input they don't control (`issue_comment`,
//! `pull_request_target`, `workflow_run`, …), end to end in mockci. Their ref is usually the
//! default branch, whose cache every pull request and push reads, so a pass they recorded would
//! be trusted everywhere. A job under one of them may skip on a pass, but never records one:
//! only `push`, `pull_request`, `merge_group`, `workflow_dispatch` and `schedule` record.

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
        ".cigen/workflows/ci.yml",
        "github:\n  on:\n    push: { branches: [main] }\n    pull_request: {}\n    \
         issue_comment: { types: [created] }\n    pull_request_target: {}\n    workflow_run: {}\n    \
         schedule: [{ cron: '0 3 * * *' }]\n    workflow_dispatch: {}\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: rust:latest\ninputs: \"@app\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    repo
}

fn on_main(name: &str, sha: &str) -> Event {
    Event::OnBranch {
        name: name.into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

#[test]
fn untrusted_triggers_run_but_record_no_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");

    for trigger in ["issue_comment", "pull_request_target", "workflow_run"] {
        let run = sim.run(WORKFLOW, &on_main(trigger, &sha)).unwrap();
        assert!(run.triggered, "{trigger}\n{run}");
        assert!(tests_ran(&run), "{trigger}");
        let job = run.job("test");
        assert!(!job.ran("Record job completion"), "{trigger}\n{run}");
        assert!(!job.ran("Save skip cache"), "{trigger}\n{run}");
    }

    // None of them left a pass, so the push to main still runs: before the fix, the first
    // `issue_comment` run's pass made it skip.
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

#[test]
fn untrusted_triggers_still_skip_on_a_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &on_main("issue_comment", &sha)).unwrap()
    ));
}

#[test]
fn schedule_and_workflow_dispatch_record_passes() {
    for trigger in ["schedule", "workflow_dispatch"] {
        let repo = fixture();
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let run = sim.run(WORKFLOW, &on_main(trigger, &sha)).unwrap();
        assert!(tests_ran(&run), "{trigger}");
        assert!(run.job("test").ran("Save skip cache"), "{trigger}\n{run}");
        assert!(
            !tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()),
            "on the Actions cache, a {trigger} run on main saves to main's scope"
        );
    }
}
