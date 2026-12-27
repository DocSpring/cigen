//! `circleci: { trust_branch_passes: "<why>" }` (#1075). The setup job looks a job's pass up
//! under the pipeline's branch, then the default branch. Off (the default), a pass recorded on a
//! feature branch never skips the job on `main`: every branch shares CircleCI's cache, so any
//! branch's code could otherwise write a pass `main` trusts. On, a pipeline on `main` reuses a
//! pass recorded on any branch for the same hash, and a changed input still runs the job. Another
//! feature branch still never reuses it.

mod support;

use cigen_mockci::{CircleciIntegration, Event, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const JOB: &str = "workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
    inputs: ['src/**']\n        steps:\n          - run: { name: Build, command: sh src/build.sh }\n";

fn config(circleci: &str) -> String {
    format!("provider: circleci\n{circleci}{JOB}")
}

const TRUSTED: &str =
    "circleci:\n  trust_branch_passes: \"everyone who can push to this repository is trusted\"\n";

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim
}

fn push(sim: &mut Simulator, branch: &str, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

/// `build` passes on `feature` with `src/build.sh` at `script`. Returns the repository, back on
/// `main`, and the simulator holding the feature branch's pass.
fn passed_on_a_branch(circleci: &str, script: &str) -> (FixtureRepo, Simulator) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(circleci))
        .write("src/build.sh", "echo build\n")
        .generate();
    repo.commit("initial");
    let mut sim = simulator(&repo);
    repo.switch("feature", true);
    repo.write("src/build.sh", script);
    let sha = repo.commit("Change the build");
    let feature = push(&mut sim, "feature", &sha);
    assert!(feature.ran("build"), "{feature}");
    repo.switch("main", false);
    (repo, sim)
}

#[test]
fn off_a_branchs_pass_never_skips_the_job_on_main() {
    let (repo, mut sim) = passed_on_a_branch("", "echo built\n");
    repo.write("src/build.sh", "echo built\n");
    let sha = repo.commit("Merge the change");
    let main = push(&mut sim, "main", &sha);
    assert!(main.ran("build"), "{main}");
}

#[test]
fn on_main_reuses_a_pass_recorded_on_any_branch() {
    let (repo, mut sim) = passed_on_a_branch(TRUSTED, "echo built\n");
    repo.write("src/build.sh", "echo built\n");
    let sha = repo.commit("Merge the change");
    let main = push(&mut sim, "main", &sha);
    assert!(!main.ran("build"), "{main}");
}

#[test]
fn on_a_changed_input_still_runs_the_job_on_main() {
    let (repo, mut sim) = passed_on_a_branch(TRUSTED, "echo built\n");
    repo.write("src/build.sh", "echo built differently\n");
    let sha = repo.commit("Merge another change");
    let main = push(&mut sim, "main", &sha);
    assert!(main.ran("build"), "{main}");
}

/// Only the default branch trusts other branches' passes.
#[test]
fn on_another_branch_still_never_reuses_it() {
    let (repo, mut sim) = passed_on_a_branch(TRUSTED, "echo built\n");
    repo.switch("other", true);
    repo.write("src/build.sh", "echo built\n");
    let sha = repo.commit("The same change");
    let other = push(&mut sim, "other", &sha);
    assert!(other.ran("build"), "{other}");
}

fn generate_error(text: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", text)
        .write("src/build.sh", "echo build\n");
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn the_setting_needs_its_reason() {
    let error = generate_error(&config("circleci:\n  trust_branch_passes: true\n"));
    assert!(error.contains("must say why"), "{error}");
}

#[test]
fn github_actions_refuses_it() {
    let error = generate_error(&format!(
        "provider: github\ngithub:\n  trust_branch_passes: \"trusted\"\n{JOB}"
    ));
    assert!(error.contains("can't work on GitHub Actions"), "{error}");
}

#[test]
fn a_pass_store_refuses_it() {
    let error = generate_error(&format!(
        "provider: circleci\npass_store: {{ url: 'https://passes.example.com' }}\n{TRUSTED}{JOB}"
    ));
    assert!(error.contains("decides itself"), "{error}");
}
