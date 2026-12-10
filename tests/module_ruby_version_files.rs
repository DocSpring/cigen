//! #593: a project may pin Ruby in `.ruby-version` (rbenv, chruby) and in `.tool-versions`
//! (asdf, mise) side by side. When they name the same Ruby, the ruby module accepts both and
//! hashes both, so a change to either reruns the job; when they disagree, it fails naming both.
//! The files sit in `api/`, away from the root's toolchain pins, so only the module hashes them.
//! `version:` beside them must name the same Ruby, and every file is hashed then too.

mod support;

use support::fixture_repo::FixtureRepo;
use support::ruby::{github_simulator, job};
use support::skip::{WORKFLOW, push, tests_ran};

fn repo(ruby_version: &str, tool_versions: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job("ubuntu-latest", ": { path: api }"),
        )
        .write("api/Gemfile", "source 'https://rubygems.org'\ngem 'rake'\n")
        .write("api/Gemfile.lock", "GEM\n  specs:\n    rake (13.2.1)\n")
        .write("api/.ruby-version", ruby_version)
        .write("api/.tool-versions", tool_versions)
        .write("lib/app.rb", "module App; end\n");
    repo
}

fn validate(repo: &FixtureRepo) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(["validate"])
        .output()
        .unwrap()
}

#[test]
fn files_that_agree_are_accepted_and_a_change_to_either_reruns_the_job() {
    let repo = repo("4.0.10\n", "ruby 4.0.10\n");
    repo.generate();
    let mut sim = github_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    // Each edit leaves the two files agreeing, so each still validates and reruns the job. The
    // first leaves the version the module reads as it was, so only the file's hash can move.
    for (file, contents) in [
        ("api/.ruby-version", "4.0.10 \n"),
        ("api/.ruby-version", "ruby-4.0.10\n"),
        ("api/.tool-versions", "ruby 4.0.10 # for asdf\n"),
        ("api/.tool-versions", "ruby 4.0.10\nnodejs 22.11.0\n"),
    ] {
        repo.write(file, contents);
        let output = validate(&repo);
        assert!(output.status.success(), "{file}: {output:?}");
        let changed = repo.commit(&format!("change {file}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "changing {file} must rerun the job\n{run}");
    }
}

#[test]
fn files_that_disagree_fail_naming_both() {
    let repo = repo("4.0.10\n", "ruby 4.0.10\n");
    assert!(validate(&repo).status.success());
    repo.write("api/.tool-versions", "ruby 3.4.1\n");
    let output = validate(&repo);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    for expected in [
        "`api/.ruby-version` pins Ruby `4.0.10` but `api/.tool-versions` pins `3.4.1`",
        "help: setup-ruby reads `api/.ruby-version`, so change the `ruby` line in `api/.tool-versions` to \
         `ruby 4.0.10`",
    ] {
        assert!(stderr.contains(expected), "{expected}\n{stderr}");
    }
}

/// A CircleCI job whose ruby module sets `version:` beside the version files in `api/`. An exact
/// image, so the hash needs no network, and a step that doesn't name `api`, so only the module
/// makes the version files inputs.
fn given(version: &str) -> String {
    format!(
        "image: cimg/ruby:3.4.1\nmodules:\n  - ruby: {{ path: api, version: '{version}' }}\n\
         inputs: \"lib/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo tested\n"
    )
}

fn hash(repo: &FixtureRepo) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap()
}

fn hashed(repo: &FixtureRepo) -> String {
    let output = hash(repo);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Writes `contents` to `path` and returns the new hash, which must differ from `before`.
fn moves(repo: &FixtureRepo, before: &str, path: &str, contents: &str) -> String {
    repo.write(path, contents);
    let after = hashed(repo);
    assert_ne!(before, after, "a change to {path} must move the hash");
    after
}

#[test]
fn version_beside_matching_files_hashes_every_file_and_a_mismatch_fails() {
    let repo = repo("3.4\n", "ruby 3.4\n");
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &given("3.4"));
    repo.commit("initial");
    let before = hashed(&repo);
    assert_eq!(
        before,
        hashed(&repo),
        "the hash is stable while nothing changes"
    );
    // Edits that leave every pin at `3.4`: only the module's inputs can move the hash.
    let before = moves(
        &repo,
        &before,
        "api/.tool-versions",
        "ruby 3.4 # for asdf\n",
    );
    let before = moves(&repo, &before, "api/.ruby-version", "3.4 \n");
    // All three to a new matching version.
    repo.write(".cigen/workflows/ci/jobs/test.yml", &given("3.4.1"))
        .write("api/.ruby-version", "ruby-3.4.1\n");
    moves(
        &repo,
        &before,
        "api/.tool-versions",
        "ruby 3.4.1 # for asdf\n",
    );
    // One file out of line.
    repo.write("api/.ruby-version", "3.4\n");
    let output = hash(&repo);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains(
            "`version: 3.4.1` doesn't match Ruby's version files: `api/.ruby-version` pins `3.4`, \
             `api/.tool-versions` pins `3.4.1`"
        ),
        "{stderr}"
    );
}
