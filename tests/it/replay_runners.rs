//! How `cigen replay` counts a GitHub job's runs from its runner: one per matrix entry, each on
//! the platform its labels name, and always running where it can't skip (no Windows release, a
//! platform the install job's build can't run on, or a runner cigen can't resolve).

use crate::support;

use support::replay::{counts, notes, report};
use support::replay_history::{IMAGE, config, five_commits, install_job_config, job};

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

/// pydantic's shape: each entry's runner under `platform`. A nested key resolves per entry; a
/// compound expression can't be told, so that entry never skips, even with a Windows release.
#[test]
fn a_nested_matrix_runner_resolves_and_a_compound_one_never_skips() {
    let strategy = "        github:\n          runs-on: ${{ matrix.platform.runs-on || 'ubuntu-latest' }}\n          strategy:\n            matrix:\n              platform:\n                - { runs-on: ubuntu-latest }\n                - { runs-on: windows-latest }\n";
    let nested = job("test", strategy).replace(" || 'ubuntu-latest'", "");
    let resolved = report(
        five_commits(&config("github", "", &nested)).path(),
        &["--last", "5"],
        &[("CIGEN_REPLAY_VERSION", "0.2.1")],
    );
    assert_eq!(counts(&resolved, "test"), (2, 8));

    let compound = job("test", strategy);
    let unresolved = report(
        five_commits(&config("github", "", &compound)).path(),
        &["--last", "5"],
        &[("CIGEN_REPLAY_VERSION", "0.2.1")],
    );
    assert_eq!(counts(&unresolved, "test"), (10, 0));
    let because = &unresolved["jobs"]["test"]["always_runs_because"];
    assert!(
        because.to_string().contains("can't resolve its runner"),
        "{because}"
    );
}

/// A runner group that is still an expression (`${{ vars.GROUP }}`) and has no labels could be
/// any runner, so its run never skips, in every install mode; with labels, they name the OS.
#[test]
fn a_runner_group_from_an_expression_never_skips() {
    let group = "        github:\n          runs-on: { group: '${{ vars.GROUP }}' }\n";
    let jobs = job("test", group)
        + &job(
            "labelled",
            &group.replace(" }", ", labels: [ubuntu-latest] }"),
        );
    let release = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[("CIGEN_REPLAY_VERSION", "0.2.1")],
    );
    assert_eq!(counts(&release, "test"), (5, 0));
    assert_eq!(counts(&release, "labelled"), (1, 4));
    let because = &release["jobs"]["test"]["always_runs_because"];
    assert!(
        because.to_string().contains("can't resolve its runner"),
        "{because}"
    );

    let install = job("build_cigen", "") + &jobs;
    let built = report(
        five_commits(&install_job_config(&install)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&built, "test"), (5, 0));
    assert_eq!(counts(&built, "labelled"), (1, 4));
}

/// A runner from an expression with a stated platform (`runner_platform`) counts as that
/// platform: on Linux it skips like a labelled job, and takes the install job's build.
#[test]
fn a_stated_platform_lets_an_expression_runner_skip() {
    let runner = "        github:\n          runs-on: '${{ vars.RUNNER }}'\n";
    let jobs = job(
        "test",
        &format!("{runner}        runner_platform: linux-x64\n"),
    ) + &job("unstated", runner);
    let release = report(
        five_commits(&config("github", "", &jobs)).path(),
        &["--last", "5"],
        &[("CIGEN_REPLAY_VERSION", "0.2.1")],
    );
    assert_eq!(counts(&release, "test"), (1, 4));
    assert_eq!(counts(&release, "unstated"), (5, 0));

    let install = job("build_cigen", "") + &jobs;
    let built = report(
        five_commits(&install_job_config(&install)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&built, "test"), (1, 4));
}

/// An include that matches a Windows entry only partly (`runner: [self-hosted]`) adds its other
/// keys and leaves the runner as it is, so the run stays on Windows: with an install job that
/// builds on Linux it never skips (GitHub's `MatrixBuilder`).
#[test]
fn a_partly_matching_include_keeps_the_entrys_runner() {
    let strategy = "        github:\n          runs-on: ${{ matrix.runner }}\n          strategy:\n            matrix:\n              runner: [[self-hosted, windows]]\n              include: [{ runner: [self-hosted], extra: x }]\n";
    let jobs = job("build_cigen", "") + &job("test", strategy);
    let built = report(
        five_commits(&install_job_config(&jobs)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&built, "test"), (5, 0));
}

/// Two includes adding the runner key in different case (`R`, then `r`): GitHub keeps one key,
/// the first's casing, with the later value, so the run is on Windows and never skips with an
/// install job that builds on Linux.
#[test]
fn an_include_key_in_another_case_replaces_the_earlier_value() {
    let strategy = "        github:\n          runs-on: ${{ matrix.R }}\n          strategy:\n            matrix:\n              os: [a]\n              include: [{ R: ubuntu-latest }, { r: windows-latest }]\n";
    let jobs = job("build_cigen", "") + &job("test", strategy);
    let built = report(
        five_commits(&install_job_config(&jobs)).path(),
        &["--last", "5"],
        &[],
    );
    assert_eq!(counts(&built, "test"), (5, 0));
}
