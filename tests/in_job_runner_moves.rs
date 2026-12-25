//! STATUS known problem 46: a job checking its own pass whose `runs-on` is an expression cigen
//! can't resolve when it generates (no `runner_platform`, or one reading `matrix`) moves to
//! another label on the same OS and architecture, such as `ubuntu-22.04` to `ubuntu-24.04`.
//! That's another image, so it must run there rather than skip on the old label's pass. The
//! job's hash step gets what `runs-on` resolved to from its own `env:`, never inline in its
//! script.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, WORKFLOW, push, simulator};

/// One job, `build`, checking its own pass, with `extra` added to it.
fn repo(extra: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
             build:\n        image: ubuntu-latest\n        inputs: ['src/**']\n{extra}        \
             steps:\n          - run: {{ name: Build, command: sh src/build.sh }}\n"
        ),
    )
    .write("src/build.sh", "echo building\n")
    .generate();
    repo
}

/// Whether `build` did its work in `run`.
fn built(run: &RunReport) -> bool {
    let build = run.job("build");
    assert_eq!(build.result, Outcome::Success, "{run}");
    let skipped = build
        .steps
        .iter()
        .any(|step| step.name == SKIP_STEP && step.outcome == Outcome::Success);
    build.ran("Build") && !skipped
}

/// Runs on `first` twice (the second skips), then on each of `then` at the same commit, which
/// must each run, and skip when run again.
fn moves(repo: &FixtureRepo, sim: &mut Simulator, name: &str, first: &str, then: &[&str]) {
    sim.var(name, first);
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(built(&run), "{run}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(!built(&again), "{again}");
    for value in then {
        sim.var(name, value);
        let moved = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
        assert!(
            built(&moved),
            "the job skipped on {value:?} with the pass from before: {moved}"
        );
        let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
        assert!(!built(&again), "{again}");
    }
}

/// A repository variable picks the runner, and no `runner_platform` is stated.
#[test]
fn a_runner_variable_moving_to_another_image_reruns_the_job() {
    let repo = repo("        github:\n          runs-on: ${{ vars.RUNNER }}\n");
    let mut sim = simulator(&repo);
    moves(&repo, &mut sim, "RUNNER", "ubuntu-22.04", &["ubuntu-24.04"]);
}

/// A runner list from JSON whose labels hold a quote and a newline: the value reaches the hash
/// step through `env:`, so neither breaks the script, and each value hashes apart.
#[test]
fn a_runner_value_with_a_quote_or_a_newline_still_moves_the_hash() {
    let repo = repo("        github:\n          runs-on: ${{ fromJSON(vars.RUNNER) }}\n");
    let mut sim = simulator(&repo);
    moves(
        &repo,
        &mut sim,
        "RUNNER",
        r#"["self-hosted", "it's"]"#,
        &[r#"["self-hosted", "it\"s"]"#, r#"["self-hosted", "a\nb"]"#],
    );
}

/// The runner's expression reaches the hash step only through a step's `env:`
/// (`CIGEN_RUNS_ON_<n>`), never inline in a `run:` script, where a `vars` value would be shell
/// text.
#[test]
fn the_runner_reaches_the_hash_step_through_env_only() {
    let repo = repo("        github:\n          runs-on: ${{ fromJSON(vars.RUNNER) }}\n");
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["build"]["steps"].as_sequence().unwrap();
    let mut passed = 0;
    for step in steps {
        if let Some(run) = step["run"].as_str() {
            assert!(!run.contains("vars.RUNNER"), "{run}");
            if run.contains("--runs-on") {
                assert!(!run.contains("${{"), "{run}");
            }
        }
        for key in ["env", "with"] {
            let Some(map) = step[key].as_mapping() else {
                continue;
            };
            for (name, value) in map {
                let value = value.as_str().unwrap_or_default();
                if value.contains("vars.RUNNER") {
                    assert_eq!(key, "env", "{step:?}");
                    assert!(
                        name.as_str().unwrap().starts_with("CIGEN_RUNS_ON_"),
                        "{step:?}"
                    );
                    assert_eq!(value, "${{ toJSON(fromJSON(vars.RUNNER)) }}");
                    passed += 1;
                }
            }
        }
    }
    assert!(passed > 0, "no step passes the runner: {text}");
}

/// A job naming an `environment` whose runner reads `vars` sees that environment's variables,
/// which no other job sees, so only its own hash step evaluates the runner: a move there still
/// reruns it.
#[test]
fn an_environments_runner_variable_moving_reruns_the_job() {
    let repo = repo(
        "        github:\n          runs-on: ${{ vars.RUNNER }}\n          environment: production\n",
    );
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(
        text.contains("CIGEN_RUNS_ON_0: ${{ toJSON(vars.RUNNER) }}"),
        "{text}"
    );
    let mut sim = simulator(&repo);
    sim.environment_var("production", "RUNNER", "ubuntu-22.04");
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(built(&run), "{run}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(!built(&again), "{again}");
    sim.environment_var("production", "RUNNER", "ubuntu-24.04");
    let moved = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(built(&moved), "{moved}");
}

/// A job that needs one whose runner moved reruns too: its hash covers the runner's value.
#[test]
fn a_job_that_needs_a_moved_runner_reruns_too() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        github:\n          \
         runs-on: ${{ vars.RUNNER }}\n        steps:\n          - run: { name: Build, command: sh src/build.sh }\n      \
         test:\n        image: ubuntu-latest\n        needs: [build]\n        inputs: ['tests/**']\n        \
         steps:\n          - run: { name: Test, command: sh tests/test.sh }\n",
    )
    .write("src/build.sh", "echo building\n")
    .write("tests/test.sh", "echo testing\n")
    .generate();
    let mut sim = simulator(&repo);
    let tested = |run: &RunReport| {
        let test = run.job("test");
        test.ran("Test")
            && !test
                .steps
                .iter()
                .any(|step| step.name == SKIP_STEP && step.outcome == Outcome::Success)
    };
    sim.var("RUNNER", "ubuntu-22.04");
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(tested(&run), "{run}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(!tested(&again), "{again}");
    sim.var("RUNNER", "ubuntu-24.04");
    let moved = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(tested(&moved), "{moved}");
}
