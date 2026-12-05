//! Jobs on Windows runners (#45). GitHub runs a step without `shell:` on Windows with
//! PowerShell, so every step cigen generates says `shell: bash` (Git Bash there). mockci models
//! a `windows-*` runner on Linux: `runner.os` is `Windows`, and it refuses to run a step that
//! would get PowerShell, so a generated step missing `shell: bash` fails these tests.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture(modules: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: windows-latest\n{modules}inputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n      shell: bash\n"
            ),
        )
        .write("src/test.sh", "echo testing\n")
        .write("README.md", "# fixture\n")
        .write(
            "Cargo.toml",
            "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .generate();
    repo
}

#[test]
fn a_windows_job_skips_when_its_inputs_are_unchanged() {
    let repo = fixture("");
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("src/test.sh", "echo testing more\n");
    let changed = repo.commit("change an input");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn every_generated_run_step_says_shell_bash() {
    let repo = fixture("modules:\n  - rust: { toolchain: stable }\n");
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    let steps = workflow["jobs"]["test"]["steps"].as_sequence().unwrap();
    let runs: Vec<_> = steps
        .iter()
        .filter(|step| step.get("run").is_some())
        .collect();
    assert!(runs.len() >= 5, "{steps:?}");
    for step in runs {
        assert_eq!(step["shell"].as_str(), Some("bash"), "{step:?}");
    }
}

/// With `cigen_install: { job }`, a job gets cigen from the install job's artifact: the step
/// that puts it on PATH must say `shell: bash` too. The install job runs on Windows, so its
/// build is one a Windows job can run.
#[test]
fn the_install_jobs_steps_say_shell_bash() {
    let repo = fixture("");
    repo.write(
        ".cigen/config.yml",
        "provider: github\ncigen_install:\n  job: build\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/build.yml",
        "image: windows-latest\nsteps:\n  - uses: actions/upload-artifact@v4\n    with:\n      name: cigen-bin\n      path: out\n",
    )
    .generate();
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    let steps = workflow["jobs"]["test"]["steps"].as_sequence().unwrap();
    let prepare = steps
        .iter()
        .find(|step| step["name"].as_str() == Some("Prepare cigen binary"))
        .unwrap_or_else(|| panic!("{steps:?}"));
    assert_eq!(prepare["shell"].as_str(), Some("bash"), "{prepare:?}");
}

/// A planned job's own steps (its hash check, `Mark the job passed`) say `shell: bash` too:
/// mockci refuses a Windows step that would get PowerShell, so the job couldn't run otherwise.
#[test]
fn a_planned_windows_job_runs_and_then_skips() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
         image: windows-latest\n        inputs: ['src/**']\n        steps:\n          - run:\n              \
         name: Run tests\n              command: sh src/test.sh\n              shell: bash\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran("Mark the job passed"), "{first}");
    assert!(first.job("cigen_gate").ran("Record test"), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(again.job("test").steps.is_empty(), "{again}");
}
