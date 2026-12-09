//! The `ruby` module end to end on GitHub Actions, in mockci: a job installs gems only when it
//! runs, a change to a file the module contributes reruns it, it restores the gems it saved, and
//! only `save_branch` saves them, under a trusted trigger. `tests/module_ruby_circleci.rs` covers CircleCI.

mod support;

use cigen_mockci::Event;
use support::fixture_repo::FixtureRepo;
use support::ruby::*;
use support::skip::{WORKFLOW, push, tests_ran};

#[test]
fn github_installs_only_when_the_job_runs() {
    let repo = fixture(
        "github",
        "ubuntu-latest",
        ": { cache: false, without: [development] }",
    );
    let mut sim = github_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first));
    let log = &first.job("test").step(INSTALL).log;
    assert!(
        log.contains("bundle install FROZEN=true WITHOUT=development"),
        "{first}"
    );
    let log = &first.job("test").step("Run tests").log;
    assert!(
        log.contains("WITHOUT=development"),
        "later steps leave out the same groups\n{first}"
    );

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&second));
    assert!(
        !installed(&second),
        "a skipped job installs nothing\n{second}"
    );
}

#[test]
fn changing_a_file_the_module_contributes_reruns_the_job() {
    // None of these is in the job's `inputs`; the ruby module adds them.
    for (path, contents) in [
        (
            "Gemfile",
            "source 'https://rubygems.org'\ngem 'rake', '~> 13'\n",
        ),
        ("Gemfile.lock", "GEM\n  specs:\n    rake (13.2.2)\n"),
        (".ruby-version", "3.4.2\n"),
        (".tool-versions", "nodejs 22.11.0\n"),
        (".bundle/config", "---\nBUNDLE_JOBS: \"4\"\n"),
        ("app.gemspec", "Gem::Specification.new\n"),
    ] {
        let repo = fixture("github", "ubuntu-latest", "");
        let mut sim = github_simulator(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "changing {path} must rerun the job\n{run}");
    }
}

#[test]
fn a_bundler_file_above_path_reruns_the_job() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job("ubuntu-latest", ": { path: api }"),
        )
        .write("api/Gemfile", "source 'https://rubygems.org'\n")
        .write("api/Gemfile.lock", "GEM\n")
        .write(".ruby-version", "3.4.1\n")
        .write("lib/app.rb", "module App; end\n")
        .generate();
    let mut sim = github_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(".bundle/config", "---\nBUNDLE_JOBS: \"4\"\n");
    let changed = repo.commit("Bundler config at the root");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn github_restores_the_gems_it_saved() {
    let repo = fixture("github", "ubuntu-latest", "");
    let mut sim = github_simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    let log = &run.job("test").step(INSTALL).log;
    assert!(!log.contains("gems restored"), "{run}");
    assert!(run.job("test").ran(SAVE), "{run}");

    repo.write("lib/app.rb", "module App; VERSION = 1; end\n");
    let changed = repo.commit("change lib");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    let log = &run.job("test").step(INSTALL).log;
    assert!(log.contains("gems restored: built for ruby 3.4.1"), "{run}");
    assert!(
        !run.job("test").ran(SAVE),
        "an exact hit saves nothing\n{run}"
    );
}

/// `pull_request_target`, `issue_comment` and `workflow_run` run in the default branch's cache
/// scope but can build a pull request's code, and Bundler trusts the gems it finds installed.
#[test]
fn only_a_trusted_trigger_saves_gems_on_github() {
    let repo = files("github", "ubuntu-latest", "");
    repo.write(
        ".cigen/workflows/ci.yml",
        "github:\n  on:\n    push: {}\n    pull_request: {}\n    pull_request_target: {}\n    \
         issue_comment: { types: [created] }\n    workflow_run: {}\n",
    )
    .generate();
    let sha = repo.commit("initial");
    let on = |name: &str| Event::OnBranch {
        name: name.into(),
        branch: "main".into(),
        sha: sha.clone(),
    };
    for (event, saves) in [
        (on("pull_request_target"), false),
        (on("issue_comment"), false),
        (on("workflow_run"), false),
        (push(&sha), true),
    ] {
        // A fresh simulator each time, so every run installs.
        let mut sim = github_simulator(&repo);
        let run = sim.run(WORKFLOW, &event).unwrap();
        assert!(run.triggered, "{event:?}\n{run}");
        assert!(installed(&run), "{event:?}\n{run}");
        assert_eq!(run.job("test").ran(SAVE), saves, "{event:?}\n{run}");
    }
}

/// Pull requests count towards the repository's 10 GB cache, so on GitHub only `save_branch`
/// saves (#493): a pull request restores `main`'s gems and saves nothing, nor does a push to
/// another branch. `save_branch: "*"` lets every branch save, as before.
#[test]
fn only_save_branch_saves_gems_and_pull_requests_restore_them() {
    let repo = files("github", "ubuntu-latest", "");
    repo.write(
        ".cigen/workflows/ci.yml",
        "github:\n  on:\n    push: {}\n    pull_request: {}\n",
    )
    .generate();
    let mut sim = github_simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(run.job("test").ran(SAVE), "main saves\n{run}");

    // A pull request that changes the lockfile misses the exact key, restores main's newest gems
    // under the prefix and saves nothing.
    repo.write("Gemfile.lock", "GEM\n  specs:\n    rake (13.2.2)\n");
    let changed = repo.commit("bump rake");
    let pull_request = Event::PullRequest {
        number: 1,
        head: "bump".into(),
        base: "main".into(),
        sha: changed.clone(),
    };
    let run = sim.run(WORKFLOW, &pull_request).unwrap();
    assert!(installed(&run), "{run}");
    let log = &run.job("test").step(INSTALL).log;
    assert!(log.contains("gems restored"), "{run}");
    assert!(
        !run.job("test").ran(SAVE),
        "a pull request saves nothing\n{run}"
    );
    let feature = Event::Push {
        branch: "bump".into(),
        sha: changed.clone(),
    };
    let run = sim.run(WORKFLOW, &feature).unwrap();
    assert!(installed(&run), "{run}");
    assert!(
        !run.job("test").ran(SAVE),
        "another branch saves nothing\n{run}"
    );

    let repo = files("github", "ubuntu-latest", ": { save_branch: '*' }");
    repo.write(
        ".cigen/workflows/ci.yml",
        "github:\n  on:\n    push: {}\n    pull_request: {}\n",
    )
    .generate();
    let mut sim = github_simulator(&repo);
    let sha = repo.commit("initial");
    let pull_request = Event::PullRequest {
        number: 1,
        head: "bump".into(),
        base: "main".into(),
        sha,
    };
    let run = sim.run(WORKFLOW, &pull_request).unwrap();
    assert!(
        run.job("test").ran(SAVE),
        "every branch saves with `*`\n{run}"
    );
}

/// Unset, `save_branch` is the repository's default branch, read from the event at run time,
/// never a literal `main`: with default branch `trunk`, a push to `trunk` saves and one to
/// `main` doesn't.
#[test]
fn unset_save_branch_saves_from_the_repositorys_default_branch() {
    let repo = files("github", "ubuntu-latest", "");
    // Every branch's pushes run, so the save condition alone decides.
    repo.write(".cigen/workflows/ci.yml", "github:\n  on:\n    push: {}\n")
        .generate();
    let sha = repo.commit("initial");
    for (branch, saves) in [("trunk", true), ("main", false)] {
        // A fresh simulator each time, so neither run restores the other's exact key.
        let mut sim = github_simulator(&repo);
        sim.default_branch("trunk");
        let event = Event::Push {
            branch: branch.into(),
            sha: sha.clone(),
        };
        let run = sim.run(WORKFLOW, &event).unwrap();
        assert!(run.triggered, "{branch}\n{run}");
        assert!(installed(&run), "{branch}\n{run}");
        assert_eq!(run.job("test").ran(SAVE), saves, "{branch}\n{run}");
    }
}

/// Bundler finds a path source's gemspecs with `{,*,*/*}.gemspec`, so `path: 'engines'` takes
/// in `engines/billing/billing.gemspec`, one folder down.
#[test]
fn changing_a_path_gems_gemspec_reruns_the_job() {
    for remote in ["engines/billing", "engines"] {
        let repo = files("github", "ubuntu-latest", ": { cache: false }");
        repo.write(
            "Gemfile.lock",
            &format!(
                "PATH\n  remote: {remote}\n  specs:\n    billing (0.1.0)\n\nGEM\n  specs:\n    rake (13.2.1)\n"
            ),
        )
        .write("engines/billing/billing.gemspec", "Gem::Specification.new\n")
        .generate();
        let mut sim = github_simulator(&repo);
        let first = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

        repo.write(
            "engines/billing/billing.gemspec",
            "Gem::Specification.new { |s| s.add_dependency 'money' }\n",
        );
        let changed = repo.commit("billing needs money");
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(tests_ran(&run), "remote `{remote}`\n{run}");
    }
}
