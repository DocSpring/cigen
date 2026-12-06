//! The `ruby` module's mockci fixture: a Ruby project tested with `modules: [ruby]`, and fakes
//! for `ruby` and `bundle`, since mockci runs steps on the host.

use super::fixture_repo::FixtureRepo;
use super::skip::simulator;
use cigen_mockci::{Event, Outcome, PipelineReport, RunReport, Simulator};

pub const INSTALL: &str = "Install gems";

pub fn job(image: &str, params: &str) -> String {
    format!(
        "image: {image}\nmodules:\n  - ruby{params}\ninputs: \"lib/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: bundle exec rake\n"
    )
}

pub fn files(provider: &str, image: &str, params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(".cigen/workflows/ci/jobs/test.yml", &job(image, params))
        .write("Gemfile", "source 'https://rubygems.org'\ngem 'rake'\n")
        .write("Gemfile.lock", "GEM\n  specs:\n    rake (13.2.1)\n")
        .write(".ruby-version", "3.4\n")
        .write("lib/app.rb", "module App; end\n");
    repo
}

pub fn fixture(provider: &str, image: &str, params: &str) -> FixtureRepo {
    let repo = files(provider, image, params);
    repo.generate();
    repo
}

/// mockci runs steps on the host, so `ruby` and `bundle` are fakes. `ruby -e` prints the Ruby
/// `version` names; `bundle install` installs one gem into `$BUNDLE_PATH`, and says whether it
/// was already there (restored from the cache).
pub fn fakes(sim: &mut Simulator, version: &str) {
    sim.provide_command(
        "ruby",
        &format!("printf 'ruby {version} x86_64-linux'\n"),
    )
    .unwrap()
    .provide_command(
        "bundle",
        "if [ \"$1\" = install ]; then\n  if [ -n \"${BUNDLE_PATH:-}\" ] && [ -f \"$BUNDLE_PATH/rake\" ]; then echo \"gems restored: $(cat \"$BUNDLE_PATH/rake\")\"; fi\n  if [ -n \"${BUNDLE_PATH:-}\" ]; then mkdir -p \"$BUNDLE_PATH\" && echo \"built for $(ruby -e x)\" > \"$BUNDLE_PATH/rake\"; fi\nfi\necho \"bundle $* FROZEN=${BUNDLE_FROZEN:-unset} WITHOUT=${BUNDLE_WITHOUT:-unset} WITH=${BUNDLE_WITH:-unset} ONLY=${BUNDLE_ONLY:-unset}\"\n",
    )
    .unwrap();
}

pub fn github_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("ruby/setup-ruby", []);
    fakes(&mut sim, "3.4.1");
    sim
}

pub const SAVE: &str = "Save gems";

pub fn installed(run: &RunReport) -> bool {
    run.job("test").ran(INSTALL)
}

pub fn circleci_run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    circleci_run_on(sim, "main", sha)
}

pub fn circleci_run_on(sim: &mut Simulator, branch: &str, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: branch.into(),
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

pub fn install_log(report: &PipelineReport) -> String {
    report.job("test").step(INSTALL).log.clone()
}
