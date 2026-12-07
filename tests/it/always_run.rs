//! `always_run: true` on a job (#35): the job runs on every push, even when nothing it hashes
//! changed, while the jobs that need it still skip on their passes. Under the planner it runs
//! the planned jobs it needs, but not those only in its `after`, and it never records a pass,
//! so a failure in a job it needs can't leave one behind.

use crate::support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{SKIP_STEP, push, simulator};

/// `setup` → `build` (always_run, after `docs`) → `test`, under `skip`.
fn fixture(skip: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      \
             setup:\n        inputs: ['setup/**']\n        steps:\n          \
             - run: {{ name: Set up, command: sh setup/setup.sh }}\n      \
             docs:\n        inputs: ['docs/**']\n        steps:\n          \
             - run: {{ name: Docs, command: sh docs/docs.sh }}\n      \
             build:\n        always_run: true\n        needs: [setup]\n        after: [docs]\n        \
             inputs: ['src/**']\n        steps:\n          \
             - run: {{ name: Build, command: sh src/build.sh }}\n      \
             test:\n        needs: [build]\n        inputs: ['tests/**']\n        steps:\n          \
             - run: {{ name: Test, command: sh tests/test.sh }}\n"
        ),
    )
    .write("setup/setup.sh", "echo setting up\n")
    .write("docs/docs.sh", "echo docs\n")
    .write("src/build.sh", "echo building\n")
    .write("tests/test.sh", "echo testing\n")
    .generate();
    repo
}

const JOBS: [(&str, &str); 4] = [
    ("setup", "Set up"),
    ("docs", "Docs"),
    ("build", "Build"),
    ("test", "Test"),
];

/// The jobs whose own step ran.
fn ran(run: &RunReport) -> Vec<&'static str> {
    JOBS.into_iter()
        .filter(|(job, name)| {
            run.job(job)
                .steps
                .iter()
                .any(|step| step.name == *name && step.outcome != Outcome::Skipped)
        })
        .map(|(job, _)| job)
        .collect()
}

#[test]
fn in_the_job_it_runs_on_every_push_while_the_job_needing_it_skips() {
    let repo = fixture("");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    assert_eq!(ran(&first), ["setup", "docs", "build", "test"], "{first}");

    let again = run(&mut sim, &push(&sha));
    assert_eq!(ran(&again), ["build"], "{again}");
    assert!(again.job("test").ran(SKIP_STEP), "{again}");
    let build = again.job("build");
    assert_eq!(build.result, Outcome::Success, "{again}");
    assert!(
        build.steps.iter().all(|step| step.name != SKIP_STEP),
        "an always_run job has no skip step\n{again}"
    );
}

#[test]
fn under_the_planner_it_runs_its_needs_but_not_its_after() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture("    skip: planner\n");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));

    // `build` runs, so `setup`, which it needs, runs with it; `docs` is only in its `after`,
    // and `test`, which needs it, skips on its pass.
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(ran(&again), ["setup", "build"], "{again}");
    // The plan leaves it out, and says why (`cigen plan` locally prints the reason).
    let workflow = std::fs::read_to_string(repo.path().join(support::skip::WORKFLOW)).unwrap();
    assert!(
        workflow.contains("build=it sets `always_run`"),
        "{workflow}"
    );
}

#[test]
fn under_the_planner_a_failed_need_stops_it_and_it_never_records() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture("    skip: planner\n");
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));

    let broken = change(&repo, "setup/setup.sh", "exit 1\n");
    let failed = run(&mut sim, &push(&broken));
    assert_eq!(failed.job("setup").result, Outcome::Failure, "{failed}");
    assert_eq!(failed.job("build").result, Outcome::Skipped, "{failed}");
    assert_eq!(
        failed.job("cigen_gate").result,
        Outcome::Failure,
        "{failed}"
    );

    // Fixed back to the first commit's tree: `setup` and `test` skip on their first passes,
    // and `build` runs as always (it has no pass to find).
    let fixed = change(&repo, "setup/setup.sh", "echo setting up\n");
    let after = run(&mut sim, &push(&fixed));
    green(&after);
    assert_eq!(ran(&after), ["setup", "build"], "{after}");
}

#[test]
fn with_a_pass_store_it_runs_and_only_the_others_are_recorded() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    use cigen_passstore::{PassStore, Scope};
    use support::pass_store::{REPOSITORY_ID, jobs_in};
    let store = PassStore::start().expect("start the pass store");
    store.set_default_branch(REPOSITORY_ID, "main");
    let repo = support::planner::fixture_with_top(
        &format!("pass_store:\n  url: {}\n", store.url()),
        "        always_run: true\n",
        "",
        "",
    );
    let mut sim = simulator(&repo);
    sim.repository_ids(REPOSITORY_ID, 7);
    sim.oidc_provider(store.oidc());
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    assert_eq!(jobs_in(&store, &Scope::Trusted), ["build", "docs"]);

    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(support::planner::ran(&again), ["build", "test"], "{again}");
}

#[test]
fn it_isnt_in_the_hash() {
    // Turning `always_run` off lets the job skip on the passes it already has: only the
    // generated steps change, never what the job hashes.
    let repo = fixture("");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    run(&mut sim, &push(&sha));
    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    repo.write(
        ".cigen/config.yml",
        &config.replace("        always_run: true\n", ""),
    )
    .generate();
    // `.cigen/` is an input of no job here, so the jobs keep their hashes.
    let off = repo.commit("turn always_run off");
    let report = run(&mut sim, &push(&off));
    assert_eq!(ran(&report), ["build"], "{report}");
    let report = run(&mut sim, &push(&off));
    assert!(ran(&report).is_empty(), "{report}");
}

#[test]
fn validate_refuses_it_on_a_step_and_on_a_job_without_inputs() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        inputs: ['src/**']\n        steps:\n          \
         - run: { name: Build, command: make }\n            always_run: true\n      \
         notify:\n        always_run: true\n        steps:\n          - run: echo hi\n",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("`always_run` is a job key")
            && error.contains("job of its own with `always_run: true`"),
        "{error}"
    );
    assert!(
        error.contains("job `notify` has no `inputs`, so it already runs on every push"),
        "{error}"
    );
}

#[test]
fn a_branch_list_isnt_built_yet() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
         deploy:\n        always_run: [main]\n        inputs: ['src/**']\n        steps:\n          \
         - run: echo deploy\n",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("jobs.deploy.always_run")
            && error.contains("a list of branches isn't built yet"),
        "{error}"
    );
}
