//! A cigen `matrix:` job is generated as one job per entry, with no provider matrix, so a
//! `matrix.` reference left in a generated job would read nothing. Every one is given the
//! instance's value: a bare `if: matrix.target != 'none'` (#106), an expression inside `${{ }}`,
//! and the steps of a command the job runs (#105). Each test gives an instance the value that
//! makes the step run and asserts it runs.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

/// Whether `job` ran the step named `name`. A step whose condition is always false in this
/// instance isn't in it at all (#1068), so it didn't run.
fn ran(job: &cigen_mockci::JobReport, name: &str) -> bool {
    (job.steps.iter())
        .any(|step| step.name == name && step.outcome != cigen_mockci::Outcome::Skipped)
}

fn fixture(steps: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/commands/cross_tests.yml",
            "description: Tests under cross\nsteps:\n  - name: Command cross step\n    if: matrix.target != 'none'\n    run: echo \"cross ${{ matrix.target }}\"\n  - name: Command native step\n    if: ${{ matrix.target == 'none' }}\n    run: echo native\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\nmatrix:\n  target: [none, aarch64]\ninputs: \"src/**\"\nsteps:\n{steps}  - name: Run tests\n    run: \"true\"\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

#[test]
fn a_bare_if_reads_the_instances_value() {
    let repo = fixture(
        "  - name: Cross step\n    if: matrix.target != 'none'\n    run: echo cross\n  - name: Native step\n    if: matrix.target == 'none'\n    run: echo native\n",
    );
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let cross = run.job("test-aarch64");
    assert!(cross.ran("Cross step"), "{run}");
    assert!(!ran(cross, "Native step"), "{run}");
    let native = run.job("test-none");
    assert!(native.ran("Native step"), "{run}");
    assert!(!ran(native, "Cross step"), "{run}");
}

#[test]
fn an_expression_reads_the_instances_value() {
    let repo = fixture(
        "  - name: Cross step\n    if: ${{ matrix.target != 'none' && github.event_name == 'push' }}\n    run: echo cross\n",
    );
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(run.job("test-aarch64").ran("Cross step"), "{run}");
    assert!(!ran(run.job("test-none"), "Cross step"), "{run}");
}

#[test]
fn a_command_gets_the_instances_values() {
    let repo = fixture("  - cross_tests\n");
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let cross = run.job("test-aarch64");
    assert!(cross.ran("Command cross step"), "{run}");
    assert!(
        cross
            .step("Command cross step")
            .log
            .contains("cross aarch64"),
        "{run}"
    );
    assert!(!ran(cross, "Command native step"), "{run}");
    let native = run.job("test-none");
    assert!(native.ran("Command native step"), "{run}");
    assert!(!ran(native, "Command cross step"), "{run}");
}

#[test]
fn no_matrix_reference_reaches_the_generated_workflow() {
    let repo = fixture(
        "  - name: Cross step\n    if: matrix.target != 'none'\n    run: echo cross\n  - cross_tests\n",
    );
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(!workflow.contains("matrix."), "{workflow}");
}

#[test]
fn a_boolean_value_stays_a_boolean() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\nmatrix:\n  experimental: [true, false]\ninputs: \"src/**\"\nsteps:\n  - name: Stable step\n    if: ${{ !matrix.experimental }}\n    run: echo stable\n  - name: Experimental step\n    if: matrix.experimental == true\n    run: echo experimental\n  - name: Run tests\n    run: \"true\"\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let stable = run.job("test-false");
    assert!(stable.ran("Stable step"), "{run}");
    assert!(!ran(stable, "Experimental step"), "{run}");
    let experimental = run.job("test-true");
    assert!(experimental.ran("Experimental step"), "{run}");
    assert!(!ran(experimental, "Stable step"), "{run}");
}

#[test]
fn a_command_with_parameters_that_reads_the_matrix_is_refused() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/commands/build.yml",
            "parameters:\n  flags: { type: string, default: --release }\nsteps:\n  - run: cargo build << parameters.flags >> --target ${{ matrix.target }}\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\nmatrix:\n  target: [aarch64]\nsteps:\n  - build\n",
        );
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("declares parameters and reads the matrix"),
        "{stderr}"
    );
}

#[test]
fn a_value_yaml_would_change_is_refused_with_its_line() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n").write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: ubuntu-latest\nmatrix:\n  - { mode: fast }\n  - { mode: 0x10 }\nsteps:\n  - run: echo ${{ matrix.mode }}\n",
    );
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "matrix value `0x10` doesn't stay as written: YAML reads it as the number 16"
        ),
        "{stderr}"
    );
    assert!(stderr.contains("test.yml:4"), "{stderr}");
    assert!(stderr.contains("Quote it (`'0x10'`)"), "{stderr}");
}

#[test]
fn a_dash_before_matrix_in_a_condition_is_another_name() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/setup-matrix.yml",
            "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - run: \"true\"\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\nneeds: [setup-matrix]\nmatrix:\n  target: [none, aarch64]\ninputs: \"src/**\"\nsteps:\n  - name: Cross step\n    if: needs.setup-matrix.result == 'success' && matrix.target != 'none'\n    run: echo cross\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(
        workflow.contains("needs.setup-matrix.result == 'success' && 'aarch64' != 'none'"),
        "{workflow}"
    );
    assert!(!workflow.contains("&& matrix."), "{workflow}");
}

/// #1068: a condition that's constant in an instance is folded, so no generated `if:` is a
/// constant (actionlint's `if-cond` rejects one), and a step that never runs in an instance
/// isn't in it.
#[test]
fn constant_conditions_are_folded_out_of_the_workflow() {
    let repo = fixture(
        "  - name: Cross step\n    if: matrix.target != 'none'\n    run: echo cross\n  - name: Native step\n    if: ${{ matrix.target == 'NONE' }}\n    run: echo native\n",
    );
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    for constant in [
        "'none' != 'none'",
        "'aarch64' != 'none'",
        "'none' == 'NONE'",
        "'aarch64' == 'NONE'",
    ] {
        assert!(!workflow.contains(constant), "{constant}:\n{workflow}");
    }
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    // GitHub's `==` ignores case, so `'none' == 'NONE'` is true.
    assert!(ran(run.job("test-none"), "Native step"), "{run}");
    assert!(!ran(run.job("test-none"), "Cross step"), "{run}");
    assert!(ran(run.job("test-aarch64"), "Cross step"), "{run}");
    assert!(!ran(run.job("test-aarch64"), "Native step"), "{run}");
}

/// Each instance hashes only the steps it runs: a change to the script of a step that runs in
/// one instance reruns that instance, and the other, which folded the step away, still skips.
#[test]
fn each_instance_reruns_when_a_step_it_runs_changes() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write("tools/cross.sh", "echo cross\n")
        .write("tools/native.sh", "echo native\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\nmatrix:\n  target: [none, aarch64]\ninputs: \"src/**\"\nsteps:\n  - name: Cross step\n    if: matrix.target != 'none'\n    run: sh tools/cross.sh\n  - name: Native step\n    if: matrix.target == 'none'\n    run: sh tools/native.sh\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("scripts");
    repo.generate();
    let mut sim = simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(ran(first.job("test-none"), "Native step"), "{first}");
    assert!(ran(first.job("test-aarch64"), "Cross step"), "{first}");
    let again = sim.run(WORKFLOW, &push(&repo.commit("again"))).unwrap();
    assert!(
        !ran(again.job("test-none"), "Native step"),
        "a pass skips: {again}"
    );
    assert!(
        !ran(again.job("test-aarch64"), "Cross step"),
        "a pass skips: {again}"
    );

    repo.write("tools/cross.sh", "echo cross again\n");
    let cross = sim.run(WORKFLOW, &push(&repo.commit("cross"))).unwrap();
    assert!(ran(cross.job("test-aarch64"), "Cross step"), "{cross}");
    assert!(!ran(cross.job("test-none"), "Native step"), "{cross}");

    repo.write("tools/native.sh", "echo native again\n");
    let native = sim.run(WORKFLOW, &push(&repo.commit("native"))).unwrap();
    assert!(ran(native.job("test-none"), "Native step"), "{native}");
    assert!(!ran(native.job("test-aarch64"), "Cross step"), "{native}");
}
