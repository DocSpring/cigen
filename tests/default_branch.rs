//! `default_branch:` (#1087): a repository whose default branch isn't `main`. On CircleCI a
//! branch's pipeline reuses the default branch's passes, and `trust_branch_passes` trusts other
//! branches on it. The GitHub default trigger runs on pushes to it. `cigen validate` warns when
//! the checkout's `origin/HEAD` names another branch and the setting is missing, and a name git
//! wouldn't accept is an error.

mod support;

use cigen_mockci::{CircleciIntegration, Event, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CIRCLECI_JOB: &str = "workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
    inputs: ['src/**']\n        steps:\n          - run: { name: Build, command: sh src/build.sh }\n";

fn circleci_repo(top: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: circleci\n{top}{CIRCLECI_JOB}"),
    )
    .write("src/build.sh", "echo build\n")
    .generate();
    repo
}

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

/// `build` passes on `master`, then a pipeline on `feature` builds the same commit.
fn feature_after_master(top: &str) -> PipelineReport {
    let repo = circleci_repo(top);
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let master = push(&mut sim, "master", &sha);
    assert!(master.ran("build"), "{master}");
    push(&mut sim, "feature", &sha)
}

#[test]
fn circleci_a_branch_reuses_the_default_branchs_passes() {
    let feature = feature_after_master("default_branch: master\n");
    assert!(!feature.ran("build"), "{feature}");
}

/// Without the setting, `main` is the default branch: `master`'s pass is only `master`'s.
#[test]
fn circleci_without_it_a_branch_ignores_masters_passes() {
    let feature = feature_after_master("");
    assert!(feature.ran("build"), "{feature}");
}

/// `trust_branch_passes` trusts other branches' passes on the default branch it names.
#[test]
fn circleci_trust_branch_passes_trusts_them_on_the_default_branch() {
    let repo = circleci_repo(
        "default_branch: master\ncircleci:\n  trust_branch_passes: \"every pusher is trusted\"\n",
    );
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let feature = push(&mut sim, "feature", &sha);
    assert!(feature.ran("build"), "{feature}");
    let master = push(&mut sim, "master", &sha);
    assert!(!master.ran("build"), "{master}");
}

/// The pushes the generated GitHub workflow runs on, with no `triggers:`.
fn github_push_branches(top: &str) -> serde_yaml::Value {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n    jobs:\n      build:\n        steps:\n          - run: echo build\n"
        ),
    )
    .generate();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    workflow["on"]["push"]["branches"].clone()
}

#[test]
fn github_the_default_trigger_runs_on_pushes_to_the_default_branch() {
    assert_eq!(
        github_push_branches("default_branch: master\n"),
        serde_yaml::from_str::<serde_yaml::Value>("[master]").unwrap()
    );
    assert_eq!(
        github_push_branches(""),
        serde_yaml::from_str::<serde_yaml::Value>("[main]").unwrap()
    );
}

fn validate(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .current_dir(repo.path())
        .output()
        .expect("run cigen validate");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn validate_warns_when_origin_head_names_another_branch() {
    let repo = circleci_repo("");
    repo.commit("initial");
    repo.git_output(&["update-ref", "refs/remotes/origin/master", "HEAD"]);
    repo.git_output(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/master",
    ]);
    let report = validate(&repo);
    assert!(
        report.contains("default_branch_unset") && report.contains("default_branch: master"),
        "{report}"
    );

    repo.write(
        ".cigen/config.yml",
        &format!("provider: circleci\ndefault_branch: master\n{CIRCLECI_JOB}"),
    );
    let report = validate(&repo);
    assert!(!report.contains("default_branch_unset"), "{report}");
}

#[test]
fn a_name_git_wouldnt_accept_is_an_error() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: circleci\ndefault_branch: \"my branch\"\n{CIRCLECI_JOB}"),
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("`default_branch: \"my branch\"` isn't a branch name git accepts"),
        "{error}"
    );
}
