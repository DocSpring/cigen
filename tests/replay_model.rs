//! `cigen replay` counts a skip only where generated CI could make one: GitHub workflows that run
//! on every push to the replayed branch, and jobs with a skip flow (`cigen::skip_flow`). Every
//! test here would have counted skips CI never makes before these rules.

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, notes, report, run};

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

/// Three commits: c1 adds everything, c2 and c3 change only the README, so every job with
/// `src/**` inputs could skip on c2 and c3.
/// Each test job's image, pinned by digest: replay counts a job on an image tag as running
/// on every commit.
const IMAGE: &str =
    "image: 'rust:latest@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'";

fn history(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("README.md", "v2");
    repo.commit_at("c2", START + DAY);
    repo.write("README.md", "v3");
    repo.commit_at("c3", START + 2 * DAY);
    repo
}

fn job(id: &str, extra: &str) -> String {
    format!(
        "      {id}:\n        {IMAGE}\n        inputs: ['src/**']\n{extra}        steps:\n          - run: cargo test\n"
    )
}

fn config(provider: &str, workflow_github: &str, jobs: &str) -> String {
    format!("provider: {provider}\nworkflows:\n  ci:\n{workflow_github}    jobs:\n{jobs}")
}

#[test]
fn a_config_without_github_is_refused() {
    let repo = history(&config("circleci", "", &job("test", "")));
    let output = run(repo.path(), &["--last", "3", "--config", "cigen.yml"], &[]);
    let message = support::replay::error_message(&output);
    assert!(
        message.contains("models only GitHub workflows"),
        "{message}"
    );

    // Each commit's own config: the commits are listed and left out.
    let report = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(report["totals"]["job_runs"], 0);
    assert_eq!(report["commits"][0]["no_github"], true);
}

#[test]
fn with_several_providers_only_github_is_modelled() {
    let repo = history(&config("[github, circleci]", "", &job("test", "")));
    let report = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(counts(&report, "test"), (1, 2));
    assert!(notes(&report).contains("only the GitHub workflows"));
}

#[test]
fn each_instance_of_a_cigen_matrix_job_skips_on_its_own() {
    let matrix = "        matrix:\n          rust: [stable, beta]\n";
    let repo = history(&config("github", "", &job("test", matrix)));
    let report = report(repo.path(), &["--last", "3"], &[]);
    for instance in ["test-stable", "test-beta"] {
        assert_eq!(counts(&report, instance), (1, 2));
        assert_eq!(report["jobs"][instance]["always_runs"], false);
    }
    assert!(!notes(&report).contains("known problem 16"));
}

#[test]
fn the_install_job_always_runs() {
    let jobs = job("build_cigen", "") + &job("test", "");
    let config = config("github", "", &jobs).replace(
        "workflows:",
        "cigen_install:\n  job: build_cigen\nworkflows:",
    );
    let report = report(history(&config).path(), &["--last", "3"], &[]);
    assert_eq!(counts(&report, "build_cigen"), (3, 0));
    assert_eq!(counts(&report, "test"), (1, 2));
}

#[test]
fn a_workflow_behind_a_trigger_filter_is_left_out_unless_named() {
    let on = "    github:\n      on:\n        push:\n          branches: [main]\n          paths: ['src/**']\n";
    let repo = history(&config("github", on, &job("test", "")));
    let report = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(report["totals"]["job_runs"], 0);
    let reason = report["left_out"]["ci"].as_str().expect("ci is left out");
    assert!(reason.contains("path filters"), "{reason}");

    let named = support::replay::report(repo.path(), &["--last", "3", "--workflow", "ci"], &[]);
    assert_eq!(counts(&named, "test"), (1, 2));
}

#[test]
fn the_default_trigger_only_runs_on_main() {
    let repo = history(&config("github", "", &job("test", "")));
    repo.git_output(&["branch", "-m", "master"]);
    let report = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(report["totals"]["job_runs"], 0);
    assert_eq!(report["model"]["replayed_branch"], "master");
    let reason = report["left_out"]["ci"].as_str().expect("ci is left out");
    assert!(reason.contains("default trigger"), "{reason}");
}

/// CI's hash step fails on a path it can't hash, such as a file whose name isn't UTF-8 in the
/// job's inputs, and a failed run records no pass. Linux only: macOS refuses such names.
#[cfg(target_os = "linux")]
#[test]
fn a_job_that_cant_be_hashed_at_one_commit_counts_as_ran_there() {
    use std::os::unix::ffi::OsStrExt;
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("github", "", &job("test", "")))
        .write("src/lib.rs", "v1");
    repo.commit_at("c1", START);
    let path = repo
        .path()
        .join("src")
        .join(std::ffi::OsStr::from_bytes(b"bad-\xff.rs"));
    std::fs::write(&path, "x").unwrap();
    repo.commit_at("c2: a file whose name isn't UTF-8", START + DAY);
    std::fs::remove_file(&path).unwrap();
    repo.commit_at("c3: removed", START + 2 * DAY);
    let report = report(repo.path(), &["--last", "3"], &[]);
    // c2 can't be hashed, so it ran; c3 has c1's hash, so it skips.
    assert_eq!(counts(&report, "test"), (2, 1));
    let errors = &report["commits"][1]["hash_errors"];
    assert_eq!(errors[0]["job"], "test", "{errors}");
}

#[test]
fn a_job_with_inputs_at_some_commits_doesnt_always_run() {
    let repo = FixtureRepo::new();
    let no_inputs =
        config("github", "", &job("test", "")).replace("        inputs: ['src/**']\n", "");
    repo.write("cigen.yml", &no_inputs)
        .write("src/lib.rs", "v1");
    repo.commit_at("c1: no inputs", START);
    repo.write("cigen.yml", &config("github", "", &job("test", "")));
    repo.commit_at("c2: inputs", START + DAY);
    repo.write("README.md", "v2");
    repo.commit_at("c3", START + 2 * DAY);
    let report = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(counts(&report, "test"), (2, 1));
    assert_eq!(report["jobs"]["test"]["always_runs"], false);
}

/// Five commits: c1 adds everything, c2 to c5 change only the README.
fn five_commits(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    for n in 2..=5 {
        repo.write("README.md", &format!("v{n}"));
        repo.commit_at(&format!("c{n}"), START + n * DAY);
    }
    repo
}

#[test]
fn each_instance_of_a_cigen_matrix_job_counts_as_a_job() {
    let matrix = "        matrix:\n          rust: ['1.80', '1.81', '1.82', '1.83']\n";
    let jobs = job("test", matrix) + &job("lint", "");
    let report = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[],
    );
    // Four instances and lint, each running once and skipping four times.
    assert_eq!(report["totals"]["job_runs"], 25);
    assert_eq!(report["totals"]["skipped"], 20);
    assert_eq!(counts(&report, "test-1_80"), (1, 4));
    assert_eq!(counts(&report, "lint"), (1, 4));
}

/// Each entry of a GitHub matrix is a run. A Windows entry skips like the others: the install
/// step installs cigen's Windows build (from 0.2.1), and a Windows job checks its own pass (#45).
#[test]
fn a_github_matrix_counts_its_entries_and_windows_entries_skip_too() {
    let strategy = "        github:\n          strategy:\n            matrix:\n              os: [ubuntu-latest, macos-latest, windows-latest]\n";
    let jobs = job("test", strategy).replace(IMAGE, "image: '${{ matrix.os }}'");
    let report = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[("CIGEN_REPLAY_VERSION", "0.2.1")],
    );
    // Three entries a commit; on c2 to c5 every entry skips.
    assert_eq!(counts(&report, "test"), (3, 12));
    assert_eq!(report["jobs"]["test"]["entries"], 3);
    assert!(!notes(&report).contains("Windows"), "{}", notes(&report));
}

/// Before 0.2.1 there's no Windows release: the release install step fails on Windows, so a
/// Windows run never skips.
#[test]
fn without_a_windows_release_windows_runs_always_run() {
    let strategy = "        github:\n          strategy:\n            matrix:\n              os: [ubuntu-latest, macos-latest, windows-latest]\n";
    let jobs = job("test", strategy).replace(IMAGE, "image: '${{ matrix.os }}'");
    let report = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[("CIGEN_REPLAY_VERSION", "0.2.0")],
    );
    assert_eq!(counts(&report, "test"), (3 + 4, 8));
    let notes = notes(&report);
    assert!(
        notes.contains("cigen 0.2.0 has no Windows release"),
        "{notes}"
    );
}

/// When cigen can't tell the install job's platform, only Linux runs can take its build; and a
/// run on another architecture can't either.
#[test]
fn a_run_that_cant_run_the_install_jobs_build_always_runs() {
    let unknown = job(
        "build_cigen",
        "        github:\n          runs-on: '${{ vars.BUILDER }}'\n",
    ) + &job("lint", "").replace(IMAGE, "image: ubuntu-latest")
        + &job("win", "").replace(IMAGE, "image: windows-latest");
    let unknown_report = report(
        five_commits(&install_job_config(&unknown)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&unknown_report, "lint"), (1, 4));
    assert_eq!(counts(&unknown_report, "win"), (5, 0));

    let arm = job("build_cigen", "") + &job("arm", "").replace(IMAGE, "image: ubuntu-24.04-arm");
    let report = report(
        five_commits(&install_job_config(&arm)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&report, "arm"), (5, 0));
}

fn install_job_config(jobs: &str) -> String {
    config("github", "", jobs).replace(
        "workflows:",
        "cigen_install:\n  job: build_cigen\nworkflows:",
    )
}

/// With `cigen_install: { job }`, a run on another OS than the install job can't run its cigen
/// build, so it can't skip (`cigen generate` refuses such a job's inputs): replay counts it as
/// always running and says why.
#[test]
fn with_an_install_job_a_run_on_another_os_always_runs() {
    let strategy = "        github:\n          strategy:\n            matrix:\n              os: [ubuntu-latest, windows-latest]\n";
    let jobs = job("build_cigen", "")
        + &job("test", strategy).replace(IMAGE, "image: '${{ matrix.os }}'")
        + &job("mac", "").replace(IMAGE, "image: macos-15");
    let config = config("github", "", &jobs).replace(
        "workflows:",
        "cigen_install:\n  job: build_cigen\nworkflows:",
    );
    let report = report(five_commits(&config).path(), &["--last", "5"], &[]);
    // The Linux entry runs once and skips four times; the Windows entry runs every time.
    assert_eq!(counts(&report, "test"), (1 + 5, 4));
    assert_eq!(counts(&report, "mac"), (5, 0));
    let notes = notes(&report);
    assert!(
        notes.contains("can't run the cigen the `cigen_install` job builds"),
        "{notes}"
    );
}

#[test]
fn a_container_job_counts_every_entry_of_its_matrix() {
    let matrix = "        github:\n          strategy:\n            matrix:\n              rust: [stable, beta, nightly]\n";
    let container = "        github:\n          container: 'rust:latest@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'\n          strategy:\n            matrix:\n              rust: [stable, beta]\n";
    let empty = "        github:\n          strategy:\n            matrix: {}\n";
    let jobs = job("image", matrix) + &job("container", container) + &job("empty", empty);
    let report = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[],
    );
    // A container image (`image: rust:latest@sha256:…`) or a `container:` runs every entry on Linux.
    assert_eq!(report["jobs"]["image"]["entries"], 3);
    assert_eq!(counts(&report, "image"), (3, 12));
    assert_eq!(report["jobs"]["container"]["entries"], 2);
    assert_eq!(counts(&report, "container"), (2, 8));
    // A matrix with no entries runs nothing.
    assert_eq!(report["jobs"]["empty"]["entries"], 0);
    assert_eq!(counts(&report, "empty"), (0, 0));
}

#[test]
fn a_github_matrix_from_an_expression_counts_as_one_run_and_says_so() {
    let strategy = "        github:\n          strategy:\n            matrix: '${{ fromJSON(vars.MATRIX) }}'\n";
    let report = report(
        five_commits(&config("github", "", &job("test", strategy))).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&report, "test"), (1, 4));
    assert!(notes(&report).contains("comes from an expression"));
}

#[test]
fn a_job_with_an_if_and_the_jobs_that_need_it_are_left_out() {
    let gated = "        github:\n          if: github.event_name == 'pull_request'\n";
    let jobs =
        job("preview", gated) + &job("comment", "        needs: [preview]\n") + &job("test", "");
    let report = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&report, "test"), (1, 4));
    assert!(report["jobs"].get("preview").is_none());
    let left_out = &report["left_out_jobs"];
    assert!(
        left_out["preview"]
            .as_str()
            .unwrap()
            .contains("pull_request"),
        "{left_out}"
    );
    assert!(
        left_out["comment"]
            .as_str()
            .unwrap()
            .contains("needs `preview`"),
        "{left_out}"
    );
}

/// A job whose need has no `inputs` always runs: that need runs on every commit, and what it
/// makes can change each time.
#[test]
fn a_job_whose_need_always_runs_always_runs() {
    let floating = "      floating:\n        image: rust:latest\n        steps:\n          - run: make install\n";
    let jobs = floating.to_string() + &job("combine", "        needs: [floating]\n");
    let report = report(
        history(&config("github", "", &jobs)).path(),
        &["--last", "3"],
        &[],
    );
    assert_eq!(counts(&report, "combine"), (3, 0));
    assert_eq!(
        report["jobs"]["combine"]["always_runs_because"][0],
        "a job it needs always runs"
    );
}

/// c1 adds everything, c2 changes only `tests/`, c3 only the README: `test` (inputs `tests/**`,
/// needing `build`) runs on c2, and `build` (inputs `src/**`) passed before.
fn build_and_test(skip: &str) -> serde_json::Value {
    let jobs = format!(
        "{}{}",
        job("build", ""),
        job("test", "        needs: [build]\n").replace("['src/**']", "['tests/**']")
    );
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("github", skip, &jobs))
        .write("src/lib.rs", "v1")
        .write("tests/a.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("tests/a.rs", "v2");
    repo.commit_at("c2: tests only", START + DAY);
    repo.write("README.md", "v2");
    repo.commit_at("c3", START + 2 * DAY);
    report(repo.path(), &["--last", "3"], &[])
}

#[test]
fn under_the_planner_a_job_that_a_running_job_needs_runs_too() {
    // The planner runs every job a running job needs: build runs on c2 with test.
    let report = build_and_test("    skip: planner\n");
    assert_eq!(counts(&report, "test"), (2, 1));
    assert_eq!(counts(&report, "build"), (2, 1));
    assert_eq!(report["commits"][1]["skipped"], serde_json::json!([]));
}

#[test]
fn in_the_job_a_job_that_a_running_job_needs_still_skips() {
    // Each job checks its own pass: build skips on c2 though test runs.
    let report = build_and_test("");
    assert_eq!(counts(&report, "test"), (2, 1));
    assert_eq!(counts(&report, "build"), (1, 2));
}

#[test]
fn under_the_planner_a_job_it_leaves_out_runs_what_it_needs() {
    // test checks its own pass (`skip: in_job`), so the planner can't tell whether it runs:
    // build runs on every commit, while test still skips on c2 and c3.
    let jobs = format!(
        "{}{}",
        job("build", ""),
        job("test", "        needs: [build]\n        skip: in_job\n")
    );
    let report = report(
        history(&config("github", "    skip: planner\n", &jobs)).path(),
        &["--last", "3"],
        &[],
    );
    assert_eq!(counts(&report, "test"), (1, 2));
    assert_eq!(counts(&report, "build"), (3, 0));
}

#[test]
fn a_job_whose_if_holds_on_every_push_counts() {
    let on_push = "        github:\n          if: github.event_name != 'pull_request'\n";
    let actor = "        github:\n          if: github.actor != 'dependabot[bot]'\n";
    let jobs =
        job("publish", on_push) + &job("after", "        needs: [publish]\n") + &job("bots", actor);
    let report = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&report, "publish"), (1, 4));
    assert_eq!(counts(&report, "after"), (1, 4));
    // Who pushed can't be told, so that job is left out, saying so.
    let left_out = &report["left_out_jobs"];
    assert!(
        left_out["bots"].as_str().unwrap().contains("may not hold"),
        "{left_out}"
    );
    assert!(left_out.get("publish").is_none(), "{left_out}");
}
