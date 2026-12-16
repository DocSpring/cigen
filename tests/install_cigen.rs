//! How a generated workflow gets cigen onto the runner (`cigen_install`): by default it downloads
//! the release that generated it and checks its checksum; `{ job: <id> }` takes cigen from a job
//! that builds it. Run end to end in mockci.

mod support;

use cigen_mockci::{Outcome, Simulator};
use support::fixture_repo::FixtureRepo;
use support::release::{VERSION, release_url, tampered_release_url};
use support::skip::{TEST_STEP, WORKFLOW, push, tests_ran};

const TEST_JOB: &str =
    "image: rust:latest\ninputs: \"src/**\"\nsteps:\n  - name: Run tests\n    run: echo testing\n";

fn fixture(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write(".cigen/workflows/ci/jobs/test.yml", TEST_JOB)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo
}

#[test]
fn workflows_install_the_release_that_generated_them() {
    let repo = fixture("provider: github\n");
    repo.generate();
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    // The job's skip-start action installs that release (#628).
    assert!(
        workflow.contains(&format!("cigen-version: {VERSION}\n")),
        "{workflow}"
    );
    assert!(!workflow.contains("build_cigen"), "{workflow}");

    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.runner_env("CIGEN_RELEASE_URL", &release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
}

#[test]
fn a_release_that_fails_its_checksum_fails_the_job() {
    let repo = fixture("provider: github\n");
    repo.generate();
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.runner_env("CIGEN_RELEASE_URL", &tampered_release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Failure, "{run}");
    assert!(!job.ran(TEST_STEP), "{run}");
    assert!(
        run.to_string().contains("doesn't match its checksum"),
        "{run}"
    );
}

#[test]
fn an_install_job_builds_cigen_for_the_jobs_after_it() {
    let repo = fixture("provider: github\ncigen_install:\n  job: build\n");
    repo.write(
        ".cigen/workflows/ci/jobs/build.yml",
        "image: rust:latest\nsteps:\n  - run: mkdir -p out && cp prebuilt/cigen out/\n  - uses: actions/upload-artifact@v4\n    with:\n      name: cigen-bin\n      path: out\n",
    )
    .generate();
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(!workflow.contains("Install cigen"), "{workflow}");

    // No release to download: the build job is the only source of cigen.
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.provide_file("prebuilt/cigen", env!("CARGO_BIN_EXE_cigen"));
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert_eq!(run.job("build").result, Outcome::Success, "{run}");
    assert!(tests_ran(&run));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
}

#[test]
fn the_install_job_must_exist_and_share_a_workflow_with_jobs_that_skip() {
    let repo = fixture("provider: github\ncigen_install:\n  job: build\n");
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        error.contains("names job `build`, which isn't defined"),
        "{error}"
    );

    repo.write(
        ".cigen/workflows/tools/jobs/build.yml",
        "image: rust:latest\nsteps:\n  - run: make\n",
    );
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(error.contains("is in another workflow"), "{error}");
}

const BUILD_JOB: &str = "image: rust:latest\nsteps:\n  - run: mkdir -p out && cp prebuilt/cigen out/\n  - uses: actions/upload-artifact@v4\n    with:\n      name: cigen-bin\n      path: out\n";

/// The install job builds cigen on Linux, which a Windows runner can't run: a Windows job
/// without inputs neither downloads that build nor waits for the job that makes it (#45).
#[test]
fn a_windows_job_takes_no_cigen_from_a_linux_install_job() {
    let repo = fixture("provider: github\ncigen_install:\n  job: build\n");
    repo.write(".cigen/workflows/ci/jobs/build.yml", BUILD_JOB)
        .write(
            ".cigen/workflows/ci/jobs/smoke.yml",
            "image: windows-latest\nsteps:\n  - run:\n      name: Smoke test\n      command: echo smoke\n      shell: bash\n",
        )
        .generate();
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    let smoke = &workflow["jobs"]["smoke"];
    assert!(smoke.get("needs").is_none(), "{smoke:?}");
    let steps: Vec<&str> = smoke["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(|step| step["name"].as_str())
        .collect();
    assert!(!steps.contains(&"Download cigen binary"), "{steps:?}");
    assert!(!steps.contains(&"Prepare cigen binary"), "{steps:?}");
    assert_eq!(
        workflow["jobs"]["test"]["needs"],
        serde_yaml::from_str::<serde_yaml::Value>("[build]").unwrap()
    );

    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.provide_file("prebuilt/cigen", env!("CARGO_BIN_EXE_cigen"));
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let smoke = run.job("smoke");
    assert_eq!(smoke.result, Outcome::Success, "{run}");
    assert!(smoke.ran("Smoke test"), "{run}");
    assert!(tests_ran(&run));
}

/// A Windows job with inputs would run the Linux cigen in its hash step: `generate` refuses it
/// and says what to do instead.
#[test]
fn a_windows_job_with_inputs_cannot_take_cigen_from_a_linux_install_job() {
    let repo = fixture("provider: github\ncigen_install:\n  job: build\n");
    repo.write(".cigen/workflows/ci/jobs/build.yml", BUILD_JOB)
        .write(
            ".cigen/workflows/ci/jobs/smoke.yml",
            "image: windows-latest\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Smoke test\n      command: echo smoke\n      shell: bash\n",
        );
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{error}");
    assert!(
        error.contains("job 'smoke' runs on Windows and checks its inputs"),
        "{error}"
    );
    assert!(error.contains("remove its `inputs`"), "{error}");
}

/// An install job in a subdirectory is generated as `build`, but `cigen_install` names its
/// config id. It must still be the install job, and never get a skip flow: it builds the cigen
/// that flow would run.
#[test]
fn an_install_job_in_a_subdirectory_builds_cigen() {
    let repo = fixture("provider: github\ncigen_install:\n  job: tools/build\n");
    repo.write(
        ".cigen/workflows/ci/jobs/tools/build.yml",
        "image: rust:latest\ninputs: \"src/**\"\nsteps:\n  - run: mkdir -p out && cp prebuilt/cigen out/\n  - uses: actions/upload-artifact@v4\n    with:\n      name: cigen-bin\n      path: out\n",
    )
    .generate();
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    let build_steps = serde_yaml::to_string(&workflow["jobs"]["build"]["steps"]).unwrap();
    assert!(!build_steps.contains("cigen hash"), "{build_steps}");

    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.provide_file("prebuilt/cigen", env!("CARGO_BIN_EXE_cigen"));
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert_eq!(run.job("build").result, Outcome::Success, "{run}");
    assert!(tests_ran(&run));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
}
