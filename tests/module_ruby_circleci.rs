//! The `ruby` module end to end on CircleCI, in mockci: a new Ruby behind the same loose pin
//! (`3.4`, from a `cimg/ruby:3.4.1` image to `3.4.2`) reruns the job and never restores gems
//! built for the other Ruby, a moving image tag is refused, and `save_branch` never restores
//! another branch's gems.

mod support;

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

/// #378: the gem cache's key file (the Ruby, the OS release and Bundler's settings) lives under
/// `/tmp/cigen/ruby`, out of the checkout, so a step that fails on any untracked or ignored file
/// (an untracked-files check, `git status --ignored`) passes after the module's steps.
/// `vendor/bundle` is in the checkout on purpose (`BUNDLE_PATH`). The key's value is unchanged,
/// and a change to `Gemfile.lock` still reruns the job.
#[test]
fn circleci_leaves_no_untracked_file_but_its_bundle_and_reruns_on_a_lockfile_change() {
    let repo = files("circleci", "cimg/ruby:3.4.1", "");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: cimg/ruby:3.4.1\nmodules:\n  - ruby\ninputs: \"lib/**\"\nsteps:\n  - run:\n      \
         name: Run tests\n      command: bundle exec rake\n  - run:\n      name: Check for untracked \
         files\n      command: git status --porcelain --ignored --untracked-files=all -- . \
         ':!vendor/bundle' && test -z \"$(git status --porcelain --ignored --untracked-files=all \
         -- . ':!vendor/bundle')\"\n",
    )
    .generate();
    let mut sim = simulator(&repo);
    fakes(&mut sim, "3.4.1");
    let first = repo.commit("initial");
    let report = circleci_run(&mut sim, &first);
    assert!(report.ran("test"), "{report}");
    assert_eq!(
        report.job("test").result,
        cigen_mockci::Outcome::Success,
        "the checkout has an untracked file\n{report}"
    );
    assert!(
        !circleci_run(&mut sim, &first).ran("test"),
        "an unchanged job skips"
    );

    repo.write(
        "Gemfile.lock",
        "GEM\n  specs:\n    rake (13.2.1)\n    minitest (5.25.4)\n",
    );
    let changed = repo.commit("lockfile");
    let report = circleci_run(&mut sim, &changed);
    assert!(
        report.ran("test"),
        "a Gemfile.lock change reruns the job\n{report}"
    );
    assert_eq!(
        report.job("test").result,
        cigen_mockci::Outcome::Success,
        "{report}"
    );
}

/// A job whose `TMPDIR` isn't `/tmp` (a macOS executor sets its own) while the module's steps
/// run. It's put back after them: cigen's own state steps still write under `$TMPDIR`.
fn job_with_tmpdir(image: &str) -> String {
    // The `$BASH_ENV` writes are refused; set aside (`strict_inputs: false`), the job runs here
    // on each commit's change.
    format!(
        "image: {image}\nmodules:\n  - ruby\ninputs: \"lib/**\"\nstrict_inputs: false\nsteps:\n  - run:\n      name: Move \
         TMPDIR\n      command: mkdir -p \"$HOME/elsewhere\" && echo 'export \
         TMPDIR=\"$HOME/elsewhere\"' >> \"$BASH_ENV\"\n  - modules: [ruby]\n  - run:\n      name: \
         Put TMPDIR back\n      command: echo 'export TMPDIR=\"$MOCKCI_TMP\"' >> \"$BASH_ENV\"\n  - \
         run:\n      name: Run tests\n      command: bundle exec rake\n"
    )
}

/// The key's `checksum` reads `/tmp/cigen/ruby/ruby-key`, which no variable moves, so the step
/// writes there whatever `TMPDIR` says. Written under `$TMPDIR`, the key would read a missing
/// file and stop telling Rubies apart.
#[test]
fn circleci_keys_the_gem_cache_by_ruby_when_tmpdir_isnt_tmp() {
    let repo = files("circleci", "cimg/ruby:3.4.1", "");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job_with_tmpdir("cimg/ruby:3.4.1"),
    )
    .generate();
    let mut sim = simulator(&repo);
    fakes(&mut sim, "3.4.1");
    let first = repo.commit("initial");
    let report = circleci_run(&mut sim, &first);
    assert_eq!(
        report.job("test").result,
        cigen_mockci::Outcome::Success,
        "{report}"
    );

    repo.write("lib/app.rb", "module App; VERSION = 1; end\n");
    let changed = repo.commit("change lib");
    let report = circleci_run(&mut sim, &changed);
    assert!(
        install_log(&report).contains("gems restored: built for ruby 3.4.1"),
        "{report}"
    );

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job_with_tmpdir("cimg/ruby:3.4.2"),
    )
    .generate();
    fakes(&mut sim, "3.4.2");
    let newer = repo.commit("Ruby 3.4.2");
    let report = circleci_run(&mut sim, &newer);
    assert!(report.ran("test"), "{report}");
    assert!(
        !install_log(&report).contains("gems restored"),
        "gems built for 3.4.1 must not load in 3.4.2\n{report}"
    );
}
