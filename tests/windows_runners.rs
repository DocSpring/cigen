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

/// A Windows job hashes its files as its checkout has them, CRLF text included (#302). A commit
/// that only pins LF in `.gitattributes` changes no input's blob, but it changes the bytes the
/// build reads, so the job must run again; a hash that normalised line endings would skip it.
#[test]
fn a_windows_job_reruns_when_gitattributes_changes_its_line_endings() {
    let repo = fixture("");
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(".gitattributes", "*.sh text eol=lf\n");
    let pinned = repo.commit("pin LF for scripts");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&pinned)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&pinned)).unwrap()));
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

/// In a `skip: planner` workflow a self-hosted Windows job checks its own pass: the planner can't
/// know that runner's git settings, which decide the line endings its checkout writes
/// (`core.autocrlf`, which mockci models). A hosted one is planned
/// (`tests/planner_hosted_windows.rs`). The job's steps say `shell: bash` too: mockci refuses a
/// Windows step that would get PowerShell.
#[test]
fn a_windows_job_in_a_planner_workflow_checks_its_own_pass() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
         image: windows-latest\n        github:\n          runs-on: [self-hosted, windows]\n        \
         inputs: ['src/**']\n        steps:\n          - run:\n              \
         name: Run tests\n              command: sh src/test.sh\n              shell: bash\n      \
         lint:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
         - run:\n              name: Lint\n              command: echo lint\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();

    // The planner plans `lint` and leaves `test` out: no hash from the plan reaches it.
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let plan = serde_yaml::to_string(&workflow["jobs"]["cigen_plan"]).unwrap();
    assert!(plan.contains("--github-job lint"), "{plan}");
    assert!(!plan.contains("--github-job test"), "{plan}");
    assert!(
        plan.contains("test=it runs on a Windows runner that isn't one of GitHub's hosted images"),
        "{plan}"
    );
    assert!(!text.contains("hash_test"), "{text}");
    let test = serde_yaml::to_string(&workflow["jobs"]["test"]).unwrap();
    assert!(!test.contains("CIGEN_EXPECT"), "{test}");

    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran("Run tests"), "{first}");
    assert!(first.job("lint").ran("Lint"), "{first}");
    assert!(
        !first.to_string().contains("differs from the plan"),
        "{first}"
    );
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!again.job("test").ran("Run tests"), "{again}");
    assert!(again.job("lint").steps.is_empty(), "{again}");

    repo.write("src/test.sh", "echo testing more\n");
    let changed = sim.run(WORKFLOW, &push(&repo.commit("change"))).unwrap();
    assert!(changed.job("test").ran("Run tests"), "{changed}");
}
