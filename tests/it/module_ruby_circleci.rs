//! The `ruby` module end to end on CircleCI, in mockci: a new Ruby behind the same loose pin
//! (`3.4`, from a `cimg/ruby:3.4.1` image to `3.4.2`) reruns the job and never restores gems
//! built for the other Ruby, a moving image tag is refused, and `save_branch` never restores
//! another branch's gems.

use crate::support;

use predicates::str::contains;
use support::ruby::*;
use support::skip::simulator;

#[test]
fn circleci_reruns_on_a_new_ruby_behind_the_same_pin_and_never_restores_its_gems() {
    let repo = fixture("circleci", "cimg/ruby:3.4.1", "");
    let mut sim = simulator(&repo);
    fakes(&mut sim, "3.4.1");
    let first = repo.commit("initial");

    let report = circleci_run(&mut sim, &first);
    assert!(report.ran("test"), "{report}");
    let log = install_log(&report);
    assert!(!log.contains("gems restored"), "{report}");
    assert!(log.contains("bundle install FROZEN=true"), "{report}");

    let report = circleci_run(&mut sim, &first);
    assert!(!report.ran("test"), "an unchanged job skips\n{report}");

    // A lib change reruns the job with the same Ruby: the gems come from the cache.
    repo.write("lib/app.rb", "module App; VERSION = 1; end\n");
    let changed = repo.commit("change lib");
    let report = circleci_run(&mut sim, &changed);
    assert!(report.ran("test"), "{report}");
    assert!(
        install_log(&report).contains("gems restored: built for ruby 3.4.1"),
        "{report}"
    );

    // `.ruby-version` still says 3.4; only the image moves to 3.4.2.
    let job = job("cimg/ruby:3.4.2", "");
    repo.write(".cigen/workflows/ci/jobs/test.yml", &job)
        .generate();
    fakes(&mut sim, "3.4.2");
    let newer = repo.commit("Ruby 3.4.2");
    let report = circleci_run(&mut sim, &newer);
    assert!(
        report.ran("test"),
        "a new Ruby must rerun the job\n{report}"
    );
    assert!(
        !install_log(&report).contains("gems restored"),
        "gems built for 3.4.1 must not load in 3.4.2\n{report}"
    );
}

/// `.ruby-version` says `3.4`, and `cimg/ruby:3.4` moves from 3.4.1 to 3.4.2 under the same
/// tag, which is all the hash sees, so cigen refuses it.
#[test]
fn circleci_refuses_an_image_tag_that_moves() {
    for image in ["cimg/ruby:3.4", "ruby:3.4-slim"] {
        let repo = files("circleci", image, "");
        support::cigen()
            .args(["generate", "--config", ".cigen"])
            .current_dir(repo.path())
            .assert()
            .failure()
            .stderr(contains("moves to each new patch release"))
            .stderr(contains(":3.4.<patch>`"));
    }
}

#[test]
fn circleci_save_branch_never_restores_another_branchs_gems() {
    let repo = fixture("circleci", "cimg/ruby:3.4.1", "");
    let mut sim = simulator(&repo);
    fakes(&mut sim, "3.4.1");
    let sha = repo.commit("initial");

    // A feature branch installs first, and saves under its own name.
    let report = circleci_run_on(&mut sim, "feature", &sha);
    assert!(report.ran("test"), "{report}");
    assert!(!install_log(&report).contains("gems restored"), "{report}");

    let report = circleci_run_on(&mut sim, "main", &sha);
    assert!(
        report.ran("test"),
        "a pass on another branch doesn't skip main\n{report}"
    );
    assert!(
        !install_log(&report).contains("gems restored"),
        "main must not restore the feature branch's gems\n{report}"
    );

    // Another branch starts from main's gems.
    repo.write("lib/app.rb", "module App; VERSION = 1; end\n");
    let changed = repo.commit("change lib");
    let report = circleci_run_on(&mut sim, "other", &changed);
    assert!(install_log(&report).contains("gems restored"), "{report}");
}
