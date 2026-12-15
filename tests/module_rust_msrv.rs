//! `toolchain: msrv` end to end (#805): the job installs the `rust-version` in `Cargo.toml`. A
//! bump to it reruns the job, which installs the new version, with no regenerate: the hash step
//! reads it from the commit and hands it to the install step.

mod support;

use support::FakeRustup;

use cigen_mockci::{RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const INSTALL_STEP: &str = "Install Rust toolchain";

fn job(path: &str) -> String {
    format!(
        "modules:\n  - rust: {{ toolchain: msrv, path: {path} }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cargo test\n"
    )
}

fn crate_manifest(version: &str) -> String {
    format!("[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nrust-version = \"{version}\"\n")
}

fn workspace_manifest(version: &str) -> String {
    format!(
        "[workspace]\nmembers = [\"crates/app\"]\n\n[workspace.package]\nrust-version = \"{version}\"\n"
    )
}

fn rust_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("Swatinem/rust-cache", [])
        .fake_rustup()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    sim
}

fn install_log(run: &RunReport) -> &str {
    &run.job("test").step(INSTALL_STEP).log
}

/// The generated workflow, which a bump to `rust-version` must leave as it is.
fn workflow(repo: &FixtureRepo) -> String {
    std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap()
}

#[test]
fn a_bump_to_rust_version_reruns_the_job_and_installs_it_without_a_regenerate() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job("."))
        .write("Cargo.toml", &crate_manifest("1.80.0"))
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let generated = workflow(&repo);
    let mut sim = rust_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        install_log(&first).contains("rustup toolchain install 1.80.0 --profile minimal"),
        "{first}"
    );
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        !tests_ran(&second),
        "nothing changed, so the job skips\n{second}"
    );

    // Only `rust-version` changes; the workflow isn't generated again.
    repo.write("Cargo.toml", &crate_manifest("1.81.0"));
    let bumped = repo.commit("bump the MSRV");
    let third = sim.run(WORKFLOW, &push(&bumped)).unwrap();
    assert!(
        tests_ran(&third),
        "a new rust-version must rerun the job\n{third}"
    );
    assert!(
        install_log(&third).contains("rustup toolchain install 1.81.0 --profile minimal"),
        "{third}"
    );
    assert!(
        !install_log(&third).contains("1.80.0"),
        "the old version must not be installed\n{third}"
    );
    // Generating again would change nothing: the workflow was up to date all along.
    repo.generate();
    assert_eq!(generated, workflow(&repo));
}

#[test]
fn a_member_that_inherits_rust_version_follows_the_workspace_s_value() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job("crates/app"))
        .write("Cargo.toml", &workspace_manifest("1.80.0"))
        .write("Cargo.lock", "version = 4\n")
        .write(
            "crates/app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nrust-version.workspace = true\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = rust_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        install_log(&first).contains("rustup toolchain install 1.80.0"),
        "{first}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    repo.write("Cargo.toml", &workspace_manifest("1.82.0"));
    let bumped = repo.commit("bump the workspace's MSRV");
    let second = sim.run(WORKFLOW, &push(&bumped)).unwrap();
    assert!(tests_ran(&second), "{second}");
    assert!(
        install_log(&second).contains("rustup toolchain install 1.82.0"),
        "{second}"
    );
}

/// One `Cargo.toml` that's the workspace and its root package, which inherits the workspace's
/// value (as loco-rs is laid out).
fn root_package_manifest(version: &str) -> String {
    format!(
        "[workspace]\nmembers = []\n\n[workspace.package]\nrust-version = \"{version}\"\n\n[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nrust-version.workspace = true\n"
    )
}

#[test]
fn a_root_package_that_inherits_rust_version_reads_its_own_workspace() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job("."))
        .write("Cargo.toml", &root_package_manifest("1.80.0"))
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = rust_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        install_log(&first).contains("rustup toolchain install 1.80.0"),
        "{first}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    repo.write("Cargo.toml", &root_package_manifest("1.82.0"));
    let bumped = repo.commit("bump the workspace's MSRV");
    let second = sim.run(WORKFLOW, &push(&bumped)).unwrap();
    assert!(tests_ran(&second), "{second}");
    assert!(
        install_log(&second).contains("rustup toolchain install 1.82.0"),
        "{second}"
    );
}

#[test]
fn package_workspace_names_the_root_whose_bump_reruns_the_job() {
    // `tools/Cargo.toml` is a nearer `[workspace]`, but the crate names the root outright.
    let root = |version: &str| {
        format!(
            "[workspace]\nmembers = [\"tools/app\"]\n\n[workspace.package]\nrust-version = \"{version}\"\n"
        )
    };
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job("tools/app"))
        .write("Cargo.toml", &root("1.80.0"))
        .write("Cargo.lock", "version = 4\n")
        .write(
            "tools/Cargo.toml",
            "[workspace]\nmembers = []\n\n[workspace.package]\nrust-version = \"1.90.0\"\n",
        )
        .write(
            "tools/app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nworkspace = \"../..\"\nrust-version.workspace = true\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = rust_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        install_log(&first).contains("rustup toolchain install 1.80.0"),
        "{first}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    repo.write("Cargo.toml", &root("1.82.0"));
    let bumped = repo.commit("bump the named root's MSRV");
    let second = sim.run(WORKFLOW, &push(&bumped)).unwrap();
    assert!(tests_ran(&second), "{second}");
    assert!(
        install_log(&second).contains("rustup toolchain install 1.82.0"),
        "{second}"
    );
}

#[test]
fn a_missing_rust_version_fails_generation_naming_the_file() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job("."))
        .write(
            "Cargo.toml",
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("`Cargo.toml`, which has none"), "{stderr}");
}

#[test]
fn circleci_refuses_msrv() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job("."))
        .write("Cargo.toml", &crate_manifest("1.80.0"))
        .write("src/lib.rs", "pub fn one() {}\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("only GitHub Actions can do"), "{stderr}");
}
