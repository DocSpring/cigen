//! `cigen replay` counts a skip only where generated CI could make one: GitHub workflows that run
//! on every push to the replayed branch, and jobs with a skip flow (`cigen::skip_flow`). Every
//! test here would have counted skips CI never makes before these rules.

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, notes, report, run};
use support::replay_history::{DAY, START, config, five_commits, history, job};

#[test]
fn a_circleci_replay_refuses_workflow() {
    let repo = history(&config("circleci", "", &job("test", "")));
    let args = ["--last", "3", "--config", "cigen.yml", "--workflow", "ci"];
    let message = support::replay::error_message(&run(repo.path(), &args, &[]));
    assert!(
        message.contains("a CircleCI replay runs the whole pipeline"),
        "{message}"
    );
}

#[test]
fn a_commit_without_github_is_left_out_of_a_github_replay() {
    let repo = history(&config("circleci", "", &job("test", "")));
    repo.write("cigen.yml", &config("github", "", &job("test", "")));
    repo.commit_at("c4", START + 3 * DAY);
    // Each commit's own config: the project's config now is GitHub's, so the commits before
    // it are listed and left out.
    let report = report(repo.path(), &["--last", "4"], &[]);
    assert_eq!(report["totals"]["job_runs"], 1);
    for commit in 0..3 {
        assert_eq!(report["commits"][commit]["no_github"], true, "{report}");
    }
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

/// One input every instance hashes moves every instance; one entry's value moves only that
/// instance (#360: replay lists the files once per commit, and each instance still hashes its own
/// entry).
#[test]
fn an_input_reruns_every_instance_and_an_entry_only_its_own() {
    let matrix = |values: &str| format!("        matrix:\n          rust: [{values}]\n");
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &config("github", "", &job("test", &matrix("stable, beta"))),
    )
    .write("src/lib.rs", "v1")
    .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("src/lib.rs", "v2");
    repo.commit_at("c2: an input", START + DAY);
    repo.write(
        "cigen.yml",
        &config("github", "", &job("test", &matrix("stable, nightly"))),
    );
    repo.commit_at("c3: beta becomes nightly", START + 2 * DAY);
    repo.write("README.md", "v2");
    repo.commit_at("c4: not an input", START + 3 * DAY);
    let report = report(repo.path(), &["--last", "4"], &[]);
    assert_eq!(counts(&report, "test-stable"), (2, 2));
    assert_eq!(counts(&report, "test-beta"), (2, 0));
    assert_eq!(counts(&report, "test-nightly"), (1, 1));
}
