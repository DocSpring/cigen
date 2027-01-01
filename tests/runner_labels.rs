//! Issue #1107: `github: { runner_labels: { macos-latest: macos-arm64 } }` says which platform a
//! runner label runs on. Under `skip: planner`, a job or matrix entry on a mapped label is
//! planned as that platform, so it skips without taking a runner, and its first step fails it on
//! a runner of another platform. The mapping never reaches the generated workflow. An unmapped
//! label, or a mapping without an architecture, leaves the job as it is today: it checks its own
//! pass in the job. A mapping to another OS, or one that contradicts an architecture the label
//! already fixes, is a config error.

mod support;

use cigen_mockci::{Outcome, RunReport};
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::plan_reasons::reason_of;
use support::planner::run;
use support::skip::{push, simulator};

const WORKFLOW: &str = ".github/workflows/ci.yml";
const MAPPED: &str = "github:\n  runner_labels:\n    macos-latest: macos-arm64\n";

/// `test` on a GitHub matrix of `ubuntu-latest` and `macos-latest` (split into a job per entry),
/// with `top` at the top of the config.
fn matrix(top: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             test:\n        image: ${{{{ matrix.os }}}}\n        inputs: ['src/**']\n        \
             github:\n          strategy:\n            fail-fast: false\n            matrix:\n              \
             os: [ubuntu-latest, macos-latest]\n        steps:\n          \
             - run: {{ name: Test, command: 'sh src/test.sh', shell: bash }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n");
    repo
}

/// `build` on `macos-latest`, with no matrix, and `top` at the top of the config.
fn single(top: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             build:\n        image: macos-latest\n        inputs: ['src/**']\n        steps:\n          \
             - run: {{ name: Build, command: 'sh src/test.sh', shell: bash }}\n"
        ),
    )
    .write("src/test.sh", "echo building\n");
    repo
}

fn workflow(repo: &FixtureRepo) -> Value {
    serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap()).unwrap()
}

fn workflow_text(repo: &FixtureRepo) -> String {
    std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap()
}

/// Whether job `id` took a runner in `run`: a job the planner skips gets none.
fn got_runner(run: &RunReport, id: &str) -> bool {
    !run.job(id).steps.is_empty()
}

/// The first step of job `id`, if it's the platform check.
fn platform_check(repo: &FixtureRepo, id: &str) -> Option<Value> {
    let workflow = workflow(repo);
    let steps = workflow["jobs"][id]["steps"].as_sequence()?.clone();
    steps
        .into_iter()
        .find(|step| step["name"].as_str() == Some("Check the runner's platform"))
}

/// The macOS entry is planned with the mapping: a second run at the same commit skips it without
/// a runner. Without the mapping it takes a runner to check its own pass.
#[test]
fn a_mapped_macos_latest_entry_skips_without_a_runner() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let mapped = matrix(MAPPED);
    mapped.generate();
    let mut sim = simulator(&mapped);
    let sha = mapped.commit("initial");
    let first = run(&mut sim, &push(&sha));
    assert_eq!(
        first.job("test-macos-latest").result,
        Outcome::Success,
        "{first}"
    );
    assert!(got_runner(&first, "test-macos-latest"), "{first}");
    let again = run(&mut sim, &push(&sha));
    assert!(!got_runner(&again, "test-ubuntu-latest"), "{again}");
    assert!(
        !got_runner(&again, "test-macos-latest"),
        "the mapped macOS entry took a runner to skip\n{again}"
    );

    let unmapped = matrix("");
    unmapped.generate();
    let mut sim = simulator(&unmapped);
    let sha = unmapped.commit("initial");
    run(&mut sim, &push(&sha));
    let again = run(&mut sim, &push(&sha));
    assert!(!got_runner(&again, "test-ubuntu-latest"), "{again}");
    assert!(got_runner(&again, "test-macos-latest"), "{again}");
}

/// The planner says why: a mapped label plans the job, with or without a matrix.
#[test]
fn the_plan_takes_the_mapped_platform() {
    let repo = single(MAPPED);
    repo.generate();
    let (verdict, reason) = reason_of(&repo, "build");
    assert!(!reason.contains("architecture"), "{verdict}: {reason}");

    let repo = single("");
    repo.generate();
    let (_, reason) = reason_of(&repo, "build");
    assert!(reason.contains("doesn't fix an architecture"), "{reason}");
}

/// cigen takes `runner_labels` out of the `github:` block: GitHub has no such workflow key, and
/// would refuse the workflow. The other keys there pass through as before. The mapped job's
/// first step checks the platform.
#[test]
fn the_mapping_never_reaches_the_workflow() {
    let repo = single(&format!("{MAPPED}  env:\n    KEPT: 'yes'\n"));
    repo.generate();
    let text = workflow_text(&repo);
    // The platform check's message names the setting; the key itself is gone.
    assert!(!text.contains("runner_labels:"), "{text}");
    assert!(workflow(&repo).get("runner_labels").is_none(), "{text}");
    assert_eq!(
        workflow(&repo)["env"]["KEPT"].as_str(),
        Some("yes"),
        "{text}"
    );
    let check = platform_check(&repo, "build").expect("a platform check step");
    let condition = check["if"].as_str().unwrap();
    assert!(
        condition.contains("runner.os != 'macOS'") && condition.contains("runner.arch != 'ARM64'"),
        "{condition}"
    );
}

/// An unmapped label, or a mapping without an architecture, leaves the job as it is today: no
/// platform check, and it checks its own pass.
#[test]
fn an_unmapped_label_or_a_mapping_without_an_architecture_changes_nothing() {
    for top in [
        "github:\n  runner_labels:\n    macos-15-large: macos-x64\n",
        "github:\n  runner_labels:\n    macos-latest: macos\n",
    ] {
        let repo = single(top);
        repo.generate();
        assert!(platform_check(&repo, "build").is_none(), "{top}");
        let (_, reason) = reason_of(&repo, "build");
        assert!(
            reason.contains("doesn't fix an architecture"),
            "{top}: {reason}"
        );
    }
}

/// GitHub moving the label to another architecture fails the job at its first step, before it
/// can record a pass under the mapped platform. mockci runs `macos-latest` as ARM64.
#[test]
fn a_runner_on_another_architecture_fails_the_job() {
    let repo = single("github:\n  runner_labels:\n    macos-latest: macos-x64\n");
    repo.generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let ran = run(&mut sim, &push(&sha));
    let build = ran.job("build");
    assert_eq!(build.result, Outcome::Failure, "{ran}");
    assert!(!build.ran("Build"), "{ran}");
    assert!(
        build
            .steps
            .iter()
            .any(|step| step.log.contains("runner_labels")),
        "{ran}"
    );
}

fn config_error(top: &str) -> String {
    let repo = single(top);
    repo.try_generate()
        .expect_err("cigen generate should refuse the mapping")
}

/// A mapping to another OS than the label's, a value that isn't a platform, or an architecture
/// the label already fixes otherwise, is an error that says what to fix.
#[test]
fn a_mapping_cigen_can_tell_is_wrong_is_a_config_error() {
    let error = config_error("github:\n  runner_labels:\n    macos-latest: linux-arm64\n");
    assert!(
        error.contains("macos-latest") && error.contains("macOS"),
        "{error}"
    );
    assert!(
        error.contains("`macos-arm64`") || error.contains("macos-"),
        "{error}"
    );

    let error = config_error("github:\n  runner_labels:\n    macos-latest: arm\n");
    assert!(error.contains("isn't a platform"), "{error}");
    assert!(error.contains("macos-arm64"), "{error}");

    let error = config_error("github:\n  runner_labels:\n    ubuntu-24.04-arm: linux-x64\n");
    assert!(error.contains("ubuntu-24.04-arm"), "{error}");
    assert!(error.contains("Arm64"), "{error}");

    let error = config_error("github:\n  runner_labels: [macos-latest]\n");
    assert!(error.contains("runner_labels"), "{error}");
}
