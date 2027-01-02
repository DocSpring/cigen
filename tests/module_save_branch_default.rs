//! #1090: on CircleCI, a module's unset `save_branch` follows `default_branch`. In a repository
//! whose default branch is `master`, the other branches restore the gems `master` saved, and
//! changing `default_branch` reruns a job whose cache steps it changes.

mod support;

use support::ruby::*;
use support::skip::simulator;

fn on_master(repo: &support::fixture_repo::FixtureRepo) {
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ndefault_branch: master\n",
    )
    .generate();
}

#[test]
fn other_branches_restore_the_default_branchs_gems() {
    let repo = files("circleci", "cimg/ruby:3.4.1", "");
    on_master(&repo);
    let mut sim = simulator(&repo);
    fakes(&mut sim, "3.4.1");
    let sha = repo.commit("initial");

    let report = circleci_run_on(&mut sim, "master", &sha);
    assert!(report.ran("test"), "{report}");
    assert!(!install_log(&report).contains("gems restored"), "{report}");

    repo.write("lib/app.rb", "module App; VERSION = 1; end\n");
    let changed = repo.commit("change lib");
    let report = circleci_run_on(&mut sim, "feature", &changed);
    assert!(report.ran("test"), "{report}");
    assert!(
        install_log(&report).contains("gems restored"),
        "a branch must start from master's gems\n{report}"
    );
}

#[test]
fn a_branch_named_main_isnt_the_default_branch() {
    let repo = files("circleci", "cimg/ruby:3.4.1", "");
    on_master(&repo);
    let mut sim = simulator(&repo);
    fakes(&mut sim, "3.4.1");
    let sha = repo.commit("initial");

    let report = circleci_run_on(&mut sim, "main", &sha);
    assert!(report.ran("test"), "{report}");

    repo.write("lib/app.rb", "module App; VERSION = 1; end\n");
    let changed = repo.commit("change lib");
    let report = circleci_run_on(&mut sim, "feature", &changed);
    assert!(report.ran("test"), "{report}");
    assert!(
        !install_log(&report).contains("gems restored"),
        "a branch must not restore the gems of a branch named main\n{report}"
    );
}

#[test]
fn changing_the_default_branch_reruns_the_job() {
    let repo = fixture("circleci", "cimg/ruby:3.4.1", "");
    let mut sim = simulator(&repo);
    fakes(&mut sim, "3.4.1");
    let sha = repo.commit("initial");
    assert!(circleci_run_on(&mut sim, "feature", &sha).ran("test"));
    assert!(
        !circleci_run_on(&mut sim, "feature", &sha).ran("test"),
        "an unchanged job skips"
    );

    on_master(&repo);
    let moved = repo.commit("default branch master");
    let report = circleci_run_on(&mut sim, "feature", &moved);
    assert!(
        report.ran("test"),
        "the job's cache steps changed, so it must run\n{report}"
    );
}
