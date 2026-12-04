//! A job that needs a cigen `matrix:` job hashes each of its instances as that instance's own
//! hash step does, so a change that reruns one instance reruns every job that needs it.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

const BUILD: &str = "matrix:\n  os: [linux, mac]\ninputs: \"src/${{ matrix.os }}/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo build ${{ matrix.os }}\n";

fn downstream(matrix: bool) -> String {
    let matrix = if matrix {
        "matrix:\n  arch: [x64]\n"
    } else {
        ""
    };
    format!(
        "{matrix}needs: [build]\ninputs: \"other/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo deploy\n"
    )
}

fn fixture(matrix_downstream: bool) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/build.yml", BUILD)
        .write(
            ".cigen/workflows/ci/jobs/deploy.yml",
            &downstream(matrix_downstream),
        )
        .write("src/linux/a", "a\n")
        .write("src/mac/b", "b\n")
        .write("other/c", "c\n")
        .generate();
    repo
}

/// True when the job did its work; false when it skipped.
fn ran(run: &RunReport, job: &str) -> bool {
    let report = run.job(job);
    assert_eq!(report.result, Outcome::Success, "{run}");
    assert_ne!(report.ran(TEST_STEP), report.ran(SKIP_STEP), "{run}");
    report.ran(TEST_STEP)
}

fn reruns_downstream(matrix_downstream: bool, deploy: &str) {
    let repo = fixture(matrix_downstream);
    let mut sim = simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(ran(&first, "build-linux") && ran(&first, "build-mac") && ran(&first, deploy));
    let same = sim.run(WORKFLOW, &push(&repo.commit("same"))).unwrap();
    assert!(!ran(&same, "build-mac") && !ran(&same, deploy), "{same}");

    repo.write("src/mac/b", "changed\n");
    let changed = sim.run(WORKFLOW, &push(&repo.commit("mac"))).unwrap();
    assert!(!ran(&changed, "build-linux"), "{changed}");
    assert!(ran(&changed, "build-mac"), "{changed}");
    assert!(
        ran(&changed, deploy),
        "a job that needs a rerun instance reruns too\n{changed}"
    );
}

#[test]
fn a_change_to_one_upstream_instance_reruns_the_plain_job_that_needs_it() {
    reruns_downstream(false, "deploy");
}

#[test]
fn a_change_to_one_upstream_instance_reruns_the_matrix_job_that_needs_it() {
    reruns_downstream(true, "deploy-x64");
}

fn rust_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("Swatinem/rust-cache", [])
        .provide_command("rustup", "echo \"rustup $*\"\n")
        .unwrap()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    sim
}

#[test]
fn a_job_that_needs_a_matrix_job_with_matrix_module_params_hashes() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "matrix:\n  rust: [stable, beta]\nmodules:\n  - rust: { toolchain: '${{ matrix.rust }}' }\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cargo test\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/deploy.yml",
            &downstream(false).replace("needs: [build]", "needs: [test]"),
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("other/c", "c\n")
        .generate();
    let mut sim = rust_simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(ran(&first, "deploy"), "{first}");
    let second = sim.run(WORKFLOW, &push(&repo.commit("same"))).unwrap();
    assert!(!ran(&second, "deploy"), "{second}");
}
