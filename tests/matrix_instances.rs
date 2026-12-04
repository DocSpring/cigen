//! A cigen `matrix:` job is generated as one job per entry, with the entry's values in its steps
//! and modules. Each instance hashes what it runs and passes its entry to `cigen hash --matrix`,
//! so it skips on its own: changing one entry reruns that entry alone, and a change to what
//! every entry runs reruns them all.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

const INSTALL_STEP: &str = "Install Rust toolchain";

fn job(channels: &str, command: &str) -> String {
    format!(
        "matrix:\n  rust: {channels}\nmodules:\n  - rust: {{ toolchain: '${{{{ matrix.rust }}}}' }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: {command}\n"
    )
}

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job("[stable, beta]", "cargo test"),
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

/// mockci runs steps on the host, so `rustup` and `cargo` are fakes that log their arguments.
fn rust_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("Swatinem/rust-cache", [])
        .provide_command("rustup", "echo \"rustup $*\"\n")
        .unwrap()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    sim
}

/// True when the instance did its work; false when it skipped.
fn ran(run: &RunReport, instance: &str) -> bool {
    let job = run.job(instance);
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert_ne!(job.ran(TEST_STEP), job.ran(SKIP_STEP), "{run}");
    job.ran(TEST_STEP)
}

#[test]
fn each_instance_installs_its_own_toolchain_and_skips_on_its_own() {
    let repo = fixture();
    let mut sim = rust_simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    for channel in ["stable", "beta"] {
        let instance = format!("test-{channel}");
        assert!(ran(&first, &instance));
        let log = &first.job(&instance).step(INSTALL_STEP).log;
        assert!(
            log.contains(&format!("rustup toolchain install {channel} ")),
            "{first}"
        );
    }
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!ran(&second, "test-stable"), "{second}");
    assert!(!ran(&second, "test-beta"), "{second}");
}

#[test]
fn changing_one_entrys_toolchain_reruns_only_that_entry() {
    let repo = fixture();
    let mut sim = rust_simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(ran(&first, "test-stable") && ran(&first, "test-beta"));

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job("[stable, nightly]", "cargo test"),
    )
    .generate();
    let second = sim
        .run(WORKFLOW, &push(&repo.commit("beta becomes nightly")))
        .unwrap();
    assert!(
        !ran(&second, "test-stable"),
        "stable is unchanged\n{second}"
    );
    assert!(ran(&second, "test-nightly"), "{second}");
    let log = &second.job("test-nightly").step(INSTALL_STEP).log;
    assert!(
        log.contains("rustup toolchain install nightly "),
        "{second}"
    );
}

#[test]
fn a_change_every_entry_runs_reruns_every_entry() {
    let repo = fixture();
    let mut sim = rust_simulator(&repo);
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(ran(&first, "test-stable") && ran(&first, "test-beta"));

    // A step every instance runs.
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job("[stable, beta]", "cargo test --all-features"),
    )
    .generate();
    let second = sim.run(WORKFLOW, &push(&repo.commit("step"))).unwrap();
    assert!(
        ran(&second, "test-stable") && ran(&second, "test-beta"),
        "{second}"
    );

    // An input, and a file the module contributes.
    for (path, contents) in [
        ("src/lib.rs", "pub fn two() {}\n"),
        ("Cargo.lock", "version = 4\n# changed\n"),
    ] {
        repo.write(path, contents);
        let run = sim.run(WORKFLOW, &push(&repo.commit(path))).unwrap();
        assert!(
            ran(&run, "test-stable") && ran(&run, "test-beta"),
            "{path}\n{run}"
        );
    }
}

#[test]
fn hash_takes_only_an_entry_the_matrix_lists() {
    let repo = fixture();
    let hash = |entry: &str| {
        support::cigen()
            .args(["hash", "--job", "test", "--matrix", entry])
            .current_dir(repo.path())
            .output()
            .unwrap()
    };
    let stable = hash(r#"{"rust": "stable"}"#);
    let beta = hash(r#"{"rust":"beta"}"#);
    assert!(stable.status.success() && beta.status.success());
    assert_ne!(stable.stdout, beta.stdout);

    let other = hash(r#"{"rust":"nightly"}"#);
    assert!(!other.status.success());
    let stderr = String::from_utf8_lossy(&other.stderr);
    assert!(
        stderr.contains(
            "isn't an entry of job `test`'s `matrix:`; its entries are { rust: stable }, { rust: beta }"
        ),
        "{stderr}"
    );
}
