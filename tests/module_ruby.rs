//! The `ruby` module end to end, in mockci: a job installs gems only when it runs, a change to
//! a file the module contributes reruns it, and on CircleCI a new Ruby behind the same loose pin
//! (`3.4`, from a `cimg/ruby:3.4.1` image to `3.4.2`) reruns it and never restores gems built
//! for the other Ruby.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const INSTALL: &str = "Install gems";

fn job(image: &str, params: &str) -> String {
    format!(
        "image: {image}\nmodules:\n  - ruby{params}\ninputs: \"lib/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: bundle exec rake\n"
    )
}

fn fixture(provider: &str, image: &str, params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(".cigen/workflows/ci/jobs/test.yml", &job(image, params))
        .write("Gemfile", "source 'https://rubygems.org'\ngem 'rake'\n")
        .write("Gemfile.lock", "GEM\n  specs:\n    rake (13.2.1)\n")
        .write(".ruby-version", "3.4\n")
        .write("lib/app.rb", "module App; end\n")
        .generate();
    repo
}

/// mockci runs steps on the host, so `ruby` and `bundle` are fakes. `ruby -e` prints the Ruby
/// `version` names; `bundle install` installs one gem into `$BUNDLE_PATH`, and says whether it
/// was already there (restored from the cache).
fn fakes(sim: &mut Simulator, version: &str) {
    sim.provide_command(
        "ruby",
        &format!("printf 'ruby {version} x86_64-linux'\n"),
    )
    .unwrap()
    .provide_command(
        "bundle",
        "if [ \"$1\" = install ]; then\n  if [ -n \"${BUNDLE_PATH:-}\" ] && [ -f \"$BUNDLE_PATH/rake\" ]; then echo \"gems restored: $(cat \"$BUNDLE_PATH/rake\")\"; fi\n  if [ -n \"${BUNDLE_PATH:-}\" ]; then mkdir -p \"$BUNDLE_PATH\" && echo \"built for $(ruby -e x)\" > \"$BUNDLE_PATH/rake\"; fi\nfi\necho \"bundle $* FROZEN=${BUNDLE_FROZEN:-unset} WITHOUT=${BUNDLE_WITHOUT:-unset}\"\n",
    )
    .unwrap();
}

fn github_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("ruby/setup-ruby", []);
    fakes(&mut sim, "3.4.1");
    sim
}

fn installed(run: &RunReport) -> bool {
    run.job("test").ran(INSTALL)
}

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

fn circleci_run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

fn install_log(report: &PipelineReport) -> String {
    report.job("test").step(INSTALL).log.clone()
}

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
