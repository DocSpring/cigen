//! Modules end to end: generate a workflow for a job that uses a module, run it in mockci, and
//! check that changing what the module depends on reruns the job. A false skip here would turn
//! a toolchain or dependency change into a green check.

mod support;

use cigen_mockci::{RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const INSTALL_STEP: &str = "Install Rust toolchain";

fn rust_fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - rust: { components: [clippy] }\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cargo test\n",
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("rust-toolchain.toml", "[toolchain]\nchannel = \"stable\"\n")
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

fn installed(run: &RunReport) -> bool {
    run.job("test").ran(INSTALL_STEP)
}

#[test]
fn the_module_runs_only_when_the_job_does() {
    let repo = rust_fixture();
    let mut sim = rust_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first));
    assert!(installed(&first), "{first}");
    let log = &first.job("test").step(INSTALL_STEP).log;
    assert!(log.contains("rustup toolchain install"), "{first}");
    assert!(log.contains("rustup component add clippy"), "{first}");

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&second));
    assert!(
        !installed(&second),
        "a skipped job installs nothing\n{second}"
    );
}

#[test]
fn changing_a_file_the_module_contributes_reruns_the_job() {
    let repo = rust_fixture();
    let mut sim = rust_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    // None of these is in the job's `inputs`; the rust module adds them.
    for (path, contents) in [
        (
            "Cargo.toml",
            "[package]\nname = \"fixture\"\nversion = \"0.2.0\"\n",
        ),
        ("crates/extra/Cargo.toml", "[package]\nname = \"extra\"\n"),
        (".cargo/config.toml", "[build]\njobs = 2\n"),
        // A nested workspace a step can `cd` into (a fuzz crate) reads its own lockfile,
        // config and toolchain file.
        ("fuzz/Cargo.lock", "version = 4\n# fuzz\n"),
        ("fuzz/.cargo/config.toml", "[build]\njobs = 3\n"),
        (
            "fuzz/rust-toolchain.toml",
            "[toolchain]\nchannel = \"nightly\"\n",
        ),
    ] {
        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        assert!(
            tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()),
            "changing {path} must rerun the job"
        );
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
    }
}

/// A crate in a workspace: cargo reads the workspace's `Cargo.toml` and `Cargo.lock` and every
/// `.cargo/config.toml` from the crate up to the root, and rustup the nearest toolchain file.
#[test]
fn a_crate_below_the_root_reruns_when_files_above_it_change() {
    for (path, contents) in [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/core\"]\n[profile.dev]\nopt-level = 1\n",
        ),
        ("Cargo.lock", "version = 4\n# changed\n"),
        (".cargo/config.toml", "[build]\njobs = 2\n"),
        ("crates/.cargo/config.toml", "[build]\njobs = 2\n"),
        ("rust-toolchain.toml", "[toolchain]\nchannel = \"beta\"\n"),
    ] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", "provider: github\n")
            .write(
                ".cigen/workflows/ci/jobs/test.yml",
                "modules:\n  - rust: { path: crates/core }\ninputs: \"crates/core/src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cd crates/core && cargo test\n",
            )
            .write("Cargo.toml", "[workspace]\nmembers = [\"crates/core\"]\n")
            .write("Cargo.lock", "version = 4\n")
            .write("crates/core/Cargo.toml", "[package]\nname = \"core\"\n")
            .write("crates/core/src/lib.rs", "pub fn one() {}\n")
            .generate();
        let mut sim = rust_simulator(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "changing {path} must rerun the job\n{run}");
    }
}

#[test]
fn changing_the_module_parameters_reruns_the_job() {
    let repo = rust_fixture();
    let mut sim = rust_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "modules:\n  - rust: { components: [clippy, rustfmt] }\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cargo test\n",
    )
    .generate();
    let changed = repo.commit("add rustfmt");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(tests_ran(&run));
    assert!(
        run.job("test")
            .step(INSTALL_STEP)
            .log
            .contains("component add clippy rustfmt"),
        "{run}"
    );
}

fn hash(repo: &FixtureRepo, extra: &[&str]) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn the_generated_modules_digest_goes_into_the_hash() {
    let repo = rust_fixture();
    repo.commit("initial");
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let digest = workflow
        .split("--modules-digest ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("the skip step passes the modules digest")
        .to_string();

    let matching = hash(&repo, &["--modules-digest", &digest]);
    assert!(matching.status.success(), "{matching:?}");
    assert!(matching.stderr.is_empty(), "{matching:?}");

    // A config generated by a cigen whose module expanded differently hashes differently, and
    // says why, so it never reuses a pass recorded for other steps.
    let stale = hash(&repo, &["--modules-digest", "0000000000000000"]);
    assert!(stale.status.success(), "{stale:?}");
    assert_ne!(stale.stdout, matching.stdout);
    let warning = String::from_utf8_lossy(&stale.stderr);
    assert!(warning.contains("Regenerate"), "{warning}");
}

#[test]
fn a_local_hash_equals_the_ci_steps_hash_for_an_unchanged_config() {
    // CI's skip step passes the digest it was generated with; locally nobody does. For a config
    // that hasn't changed since it was generated, both must give the same hash, so what
    // `cigen hash --job` and `cigen explain` show is what CI looks up.
    let repo = rust_fixture();
    repo.commit("initial");
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let digest = workflow
        .split("--modules-digest ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("the skip step passes the modules digest")
        .to_string();

    let ci = hash(&repo, &["--modules-digest", &digest]);
    let local = hash(&repo, &[]);
    assert!(
        ci.status.success() && local.status.success(),
        "{ci:?} {local:?}"
    );
    assert_eq!(
        String::from_utf8_lossy(&local.stdout),
        String::from_utf8_lossy(&ci.stdout)
    );
    let explained = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test", "--format", "json"])
        .output()
        .unwrap();
    let explained: serde_json::Value = serde_json::from_slice(&explained.stdout).unwrap();
    assert_eq!(
        explained["hash"].as_str().unwrap(),
        String::from_utf8_lossy(&ci.stdout).trim()
    );
}

#[test]
fn an_unknown_module_or_parameter_fails_generation_with_a_fix() {
    for (modules, expected) in [
        ("- rsut", "did you mean `rust`?"),
        (
            "- rust: { component: [clippy] }",
            "did you mean `components`?",
        ),
        ("- rust\n  - rust", "listed twice"),
        (
            "- services: { redis: '7' }\n  - services: { redis: '7' }",
            "`services` is listed twice\n  help: list it once",
        ),
    ] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", "provider: github\n")
            .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
            .write(
                ".cigen/workflows/ci/jobs/test.yml",
                &format!("modules:\n  {modules}\nsteps:\n  - run: cargo test\n"),
            );
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["generate"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{modules}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{modules}: {stderr}");
        // The error says where: the job's file and the module's place in its `modules:`.
        assert!(
            stderr
                .contains(".cigen/workflows/ci/jobs/test.yml (at workflows.ci.jobs.test.modules."),
            "{modules}: {stderr}"
        );
    }
}
