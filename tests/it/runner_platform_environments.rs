//! A job naming a GitHub `environment` sees the environment's variables in `vars`, in place of
//! the repository's. When such a job's hash covers a stated runner that reads `vars` (its own,
//! or that of a job it needs), its hash step evaluates the runner with other values than the
//! runner was picked with, or than the jobs without the environment, so a pass could be found
//! under another runner. `cigen generate` refuses that, in both skip modes.
//!
//! Each case runs as a scenario in mockci (whose jobs see their environment's variables) if the
//! config generates: then the job that needs the moved runner must rerun. With the refusal in
//! place, each case passes on the refusal; without it, each fails on the false skip.

use crate::support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::run;
use support::skip::{push, simulator};

/// `build` states a runner reading `vars`; `deploy` needs it. `environment` goes on `env_on`.
fn repo(skip: &str, env_on: &str, environment: &str, runs_on: &str) -> FixtureRepo {
    let line = format!("          environment: {environment}\n");
    let build_env = if env_on == "build" { line.as_str() } else { "" };
    let deploy_github = if env_on == "deploy" {
        format!("        github:\n{line}")
    } else {
        String::new()
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: {skip}\n    jobs:\n      build:\n        \
             inputs: ['src/**']\n        runner_platform: linux\n        github:\n          \
             runs-on: {runs_on}\n{build_env}        \
             steps:\n          - run: {{ name: Build, command: sh src/t.sh }}\n      deploy:\n        \
             image: rust:latest\n        needs: [build]\n        inputs: ['deploy/**']\n{deploy_github}        \
             steps:\n          - run: {{ name: Deploy, command: sh deploy/d.sh }}\n"
        ),
    )
    .write("src/t.sh", "echo building\n")
    .write("deploy/d.sh", "echo deploying\n");
    repo
}

const VARS_RUNNER: &str = "\"${{ vars.RUNNER || 'ubuntu-latest' }}\"";

/// Whether `job` did its work: it ran, and its `step` succeeded.
fn worked(run: &RunReport, job: &str, step: &str) -> bool {
    let job = run.job(job);
    job.result == Outcome::Success
        && job
            .steps
            .iter()
            .any(|report| report.name == step && report.outcome == Outcome::Success)
}

/// Generates the config, which must be refused with a message saying what to change. If it
/// isn't, runs the scenario: two pushes, then `flip` moves `build`'s runner to another Linux
/// runner, and `build` and `deploy` must both rerun.
fn refused_or_reruns(
    repo: &FixtureRepo,
    setup: impl Fn(&mut Simulator),
    flip: impl Fn(&mut Simulator),
) {
    match repo.try_generate() {
        Err(error) => {
            assert!(error.contains("has a GitHub `environment`"), "{error}");
            assert!(error.contains("a literal `runs-on`"), "{error}");
            assert!(error.contains("move the `environment` off"), "{error}");
        }
        Ok(()) => {
            let mut sim = simulator(repo);
            setup(&mut sim);
            let sha = repo.commit("initial");
            run(&mut sim, &push(&sha));
            run(&mut sim, &push(&sha));
            flip(&mut sim);
            let flipped = run(&mut sim, &push(&sha));
            assert!(
                worked(&flipped, "build", "Build"),
                "build didn't rerun\n{flipped}"
            );
            assert!(
                worked(&flipped, "deploy", "Deploy"),
                "false skip of deploy\n{flipped}"
            );
        }
    }
}

/// The environment is on the stated job. The environment's variable moves `build`; `deploy`,
/// without the environment, would hash `build`'s runner with the repository's variable.
fn environment_on_the_stated_job(skip: &str, environment: &str) {
    environment_on_the_stated_job_with(skip, environment, VARS_RUNNER);
}

fn environment_on_the_stated_job_with(skip: &str, environment: &str, runs_on: &str) {
    let repo = repo(skip, "build", environment, runs_on);
    refused_or_reruns(
        &repo,
        |sim| {
            sim.var("RUNNER", "ubuntu-latest").environment_var(
                "production",
                "RUNNER",
                "ubuntu-latest",
            );
        },
        |sim| {
            sim.environment_var("production", "RUNNER", "ubuntu-24.04");
        },
    );
}

/// The environment is on the job that needs the stated one, and its variable differs from the
/// repository's. `deploy` hashes `build`'s runner with the environment's value, so its passes
/// are recorded under that value while `build` runs on the repository's. When the repository's
/// variable moves `build` to the environment's value, `deploy` would find a pass recorded while
/// `build` ran elsewhere.
fn environment_on_the_needing_job(skip: &str) {
    environment_on_the_needing_job_with(skip, VARS_RUNNER);
}

fn environment_on_the_needing_job_with(skip: &str, runs_on: &str) {
    let repo = repo(skip, "deploy", "production", runs_on);
    refused_or_reruns(
        &repo,
        |sim| {
            sim.var("RUNNER", "ubuntu-latest").environment_var(
                "production",
                "RUNNER",
                "ubuntu-24.04",
            );
        },
        |sim| {
            sim.var("RUNNER", "ubuntu-24.04");
        },
    );
}

#[test]
fn an_environment_on_the_stated_job_under_the_planner() {
    environment_on_the_stated_job("planner", "production");
}

#[test]
fn an_environment_on_the_stated_job_in_job() {
    environment_on_the_stated_job("in_job", "production");
}

#[test]
fn an_environment_named_by_an_expression_on_the_stated_job() {
    environment_on_the_stated_job(
        "planner",
        "\"${{ github.ref == 'refs/heads/main' && 'production' || 'staging' }}\"",
    );
}

#[test]
fn an_environment_on_the_needing_job_under_the_planner() {
    environment_on_the_needing_job("planner");
}

#[test]
fn an_environment_on_the_needing_job_in_job() {
    environment_on_the_needing_job("in_job");
}

/// Context names are case-insensitive in GitHub's expressions: `VARS.RUNNER` reads `vars` too.
const UPPER_VARS_RUNNER: &str = "\"${{ VARS.RUNNER || 'ubuntu-latest' }}\"";
const MIXED_VARS_RUNNER: &str = "\"${{ Vars.RUNNER || 'ubuntu-latest' }}\"";
/// A `}}` inside a string literal doesn't end the expression, so the `vars` after it is read.
const BRACES_IN_A_LITERAL: &str =
    "\"${{ format('{0}{1}', '}}' == 'x' && 'x' || '', vars.RUNNER || 'ubuntu-latest') }}\"";

#[test]
fn a_runner_reading_vars_in_upper_or_mixed_case_is_refused_beside_an_environment() {
    for runner in [UPPER_VARS_RUNNER, MIXED_VARS_RUNNER] {
        environment_on_the_stated_job_with("planner", "production", runner);
        environment_on_the_needing_job_with("planner", runner);
        environment_on_the_needing_job_with("in_job", runner);
    }
}

#[test]
fn a_runner_reading_vars_after_braces_in_a_literal_is_refused_beside_an_environment() {
    environment_on_the_stated_job_with("planner", "production", BRACES_IN_A_LITERAL);
    environment_on_the_needing_job_with("planner", BRACES_IN_A_LITERAL);
    environment_on_the_needing_job_with("in_job", BRACES_IN_A_LITERAL);
}

/// With no environment anywhere, a runner read through `VARS` is evaluated like `vars`: moving
/// it to another Linux label reruns the stated job and the job that needs it.
#[test]
fn an_upper_case_vars_runner_without_an_environment_reruns_when_it_moves() {
    for runner in [UPPER_VARS_RUNNER, BRACES_IN_A_LITERAL] {
        let repo = repo("planner", "none", "", runner);
        repo.try_generate().expect("generates");
        let mut sim = simulator(&repo);
        sim.var("RUNNER", "ubuntu-latest");
        let sha = repo.commit("initial");
        run(&mut sim, &push(&sha));
        let again = run(&mut sim, &push(&sha));
        assert_eq!(
            again.job("build").result,
            Outcome::Skipped,
            "{runner}\n{again}"
        );
        sim.var("RUNNER", "ubuntu-24.04");
        let moved = run(&mut sim, &push(&sha));
        assert!(
            worked(&moved, "build", "Build"),
            "{runner}: build didn't rerun\n{moved}"
        );
        assert!(
            worked(&moved, "deploy", "Deploy"),
            "{runner}: false skip of deploy\n{moved}"
        );
    }
}

/// A runner that reads only `github` is the same with or without the environment: the config
/// generates, and the job that needs it still skips and reruns as it should.
#[test]
fn a_runner_that_reads_no_vars_may_sit_beside_an_environment() {
    let runner = "\"${{ github.ref == 'refs/heads/main' && 'ubuntu-24.04' || 'ubuntu-latest' }}\"";
    let repo = repo("planner", "deploy", "production", runner);
    repo.try_generate().expect("generates");
    let mut sim = simulator(&repo);
    sim.environment_var("production", "RUNNER", "macos-latest");
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    assert!(worked(&first, "build", "Build"), "{first}");
    assert!(worked(&first, "deploy", "Deploy"), "{first}");
    let again = run(&mut sim, &push(&sha));
    assert_eq!(again.job("build").result, Outcome::Skipped, "{again}");
    assert_eq!(again.job("deploy").result, Outcome::Skipped, "{again}");
}

/// mockci: a job naming an environment sees its variables in `vars`, in its steps and its
/// `runs-on`, in place of the repository's; a job naming none sees the repository's.
#[test]
fn mockci_gives_a_job_its_environments_variables() {
    let repo = FixtureRepo::new();
    repo.write(
        ".github/workflows/ci.yml",
        "on: push\njobs:\n  plain:\n    runs-on: ${{ vars.RUNNER }}\n    steps:\n      \
         - run: test \"${{ vars.RUNNER }}\" = ubuntu-latest && test \"$RUNNER_OS\" = Linux\n  \
         staged:\n    runs-on: ${{ vars.RUNNER }}\n    environment: production\n    steps:\n      \
         - run: test \"${{ vars.RUNNER }}\" = macos-latest && test \"$RUNNER_OS\" = macOS\n",
    );
    let mut sim = simulator(&repo);
    sim.var("RUNNER", "ubuntu-latest")
        .environment_var("production", "RUNNER", "macos-latest");
    let sha = repo.commit("initial");
    let report = run(&mut sim, &push(&sha));
    assert_eq!(report.job("plain").result, Outcome::Success, "{report}");
    assert_eq!(report.job("staged").result, Outcome::Success, "{report}");
}
