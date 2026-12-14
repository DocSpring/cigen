//! A stand-in (`when_skipped:`, #545) holds to its job's own `if`: a job that runs only on a
//! push has a stand-in that runs only on a push. Before, the stand-in dropped the job's `if`,
//! so a push-only deploy's stand-in ran on every pull request, with the job's environment and
//! secrets.
//!
//! The workflow: `deploy` hashes `src/` and runs only on a push; its stand-in reports.

mod support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::playwright::pr;
use support::skip::{push, simulator};

const STAND_IN: &str = "cigen_skipped_deploy";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         deploy:\n        inputs: ['src/**']\n        github:\n          \
         if: github.event_name == 'push'\n        \
         when_skipped:\n          steps:\n            - run: { name: Report, command: echo reported }\n        \
         steps:\n          - run: { name: Deploy, command: sh src/deploy.sh }\n",
    )
    .write("src/deploy.sh", "echo deploy\n")
    .generate();
    repo
}

#[test]
fn the_stand_in_holds_to_the_jobs_own_if() {
    let repo = fixture();
    let workflow = std::fs::read_to_string(repo.path().join(support::skip::WORKFLOW)).unwrap();
    let plan = support::planner_steps::plan_output(&workflow, "plan", "deploy");
    assert!(
        workflow.contains(&format!(
            "if: ${{{{ needs.cigen_plan.outputs.{plan} == 'skip' && (github.event_name == 'push') }}}}"
        )),
        "{workflow}"
    );
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    assert_eq!(first.job("deploy").result, Outcome::Success, "{first}");
    assert_eq!(first.job(STAND_IN).result, Outcome::Skipped, "{first}");

    // A pull request that changes nothing the job hashes: the job's own `if` is false, and so is
    // its stand-in's. The gate takes that skip, as it takes the job's.
    let on_pr = run(&mut sim, &pr(&change(&repo, "README.md", "unrelated\n")));
    green(&on_pr);
    assert_eq!(on_pr.job("deploy").result, Outcome::Skipped, "{on_pr}");
    assert_eq!(on_pr.job(STAND_IN).result, Outcome::Skipped, "{on_pr}");

    // On a push the plan skips the job, and its stand-in reports in its place.
    let pushed = run(&mut sim, &push(&change(&repo, "README.md", "again\n")));
    green(&pushed);
    assert_eq!(pushed.job("deploy").result, Outcome::Skipped, "{pushed}");
    assert_eq!(pushed.job(STAND_IN).result, Outcome::Success, "{pushed}");
}

/// A job with GitHub's own matrix has a stand-in with the same `strategy`, so one that reads
/// `matrix` has it to read (#585).
#[test]
fn the_stand_in_takes_the_jobs_strategy() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         deploy:\n        inputs: ['src/**']\n        github:\n          \
         strategy: { matrix: { region: [east, west] } }\n        \
         when_skipped:\n          steps:\n            - run: echo \"${{ matrix.region }}\"\n        \
         steps:\n          - run: { name: Deploy, command: sh src/deploy.sh }\n",
    )
    .write("src/deploy.sh", "echo deploy\n")
    .generate();
    let text = std::fs::read_to_string(repo.path().join(support::skip::WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    assert_eq!(
        workflow["jobs"][STAND_IN]["strategy"], workflow["jobs"]["deploy"]["strategy"],
        "{text}"
    );
    assert!(
        workflow["jobs"][STAND_IN]["strategy"]["matrix"]["region"].is_sequence(),
        "{text}"
    );
}
