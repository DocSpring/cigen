//! A `when_placed` job's `forced` form (#964): a pipeline started with `force_default` places
//! nothing, so a watcher that started it again would leave its own cancelled job's check red. The
//! job's `forced` form runs in that pipeline under the job's own name, so its check replaces the
//! red one. Every other pipeline treats the job as before.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

/// `test` has a `home` form, which the command reads from `placements.txt`. `watchdog` runs only
/// when a job is placed under `home`, and in its `forced` form in a forced pipeline.
const CONFIG: &str = "provider: circleci
placements:
  command: ./place-jobs
  force_default: force_cloud
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['tests/**']
        steps:
          - run: { name: Test, command: echo test on cloud }
        placements:
          home:
            steps:
              - run: { name: Test, command: echo test at home }
      watchdog:
        image: cimg/base:current
        when_placed: [home]
        steps:
          - run: { name: Watch, command: 'echo \"watching [$CIGEN_PLACED_JOBS]\"' }
        placements:
          forced:
            steps:
              - run: { name: Watch, command: echo nothing to watch }
";

fn fixture(placements: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("tests/test.txt", "test\n")
        .write("place-jobs", "#!/bin/sh\ncat placements.txt\n")
        .write("placements.txt", placements);
    use std::os::unix::fs::PermissionsExt;
    let path = repo.path().join("place-jobs");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    repo.generate();
    let sha = repo.commit("initial");
    (repo, sha)
}

type Report = cigen_mockci::PipelineReport;

fn run(repo: &FixtureRepo, sha: &str, force: bool) -> Report {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_RUST_DIST_URL", &support::rust_dist_url())
        .runner_env("CIGEN_NODE_DIST_URL", &support::node_dist_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    let mut parameters = serde_json::Map::new();
    if force {
        parameters.insert("force_cloud".into(), true.into());
    }
    let push = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim
        .run_circleci_with(&push, parameters)
        .expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

fn ran(report: &Report) -> Vec<String> {
    report.workflows["ci"].jobs.keys().cloned().collect()
}

fn log(report: &Report, job: &str) -> String {
    (report.job(job).steps.iter())
        .map(|step| step.log.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A forced pipeline runs every job as written, and the watchdog in its `forced` form, under its
/// own name, whatever the command would have placed.
#[test]
fn a_forced_pipeline_runs_the_forced_form() {
    let (repo, sha) = fixture("test=home\n");
    let report = run(&repo, &sha, true);
    assert!(log(&report, "test").contains("test on cloud"), "{report}");
    assert_eq!(report.job("watchdog").result, Outcome::Success, "{report}");
    assert!(
        log(&report, "watchdog").contains("nothing to watch"),
        "{report}"
    );
    assert!(
        !ran(&report).iter().any(|job| job.contains("__")),
        "{report}"
    );
}

/// A forced pipeline's place step says which jobs run in their `forced` form (#971).
#[test]
fn a_forced_pipeline_names_the_forced_forms() {
    let (repo, sha) = fixture("test=home\n");
    let report = run(&repo, &sha, true);
    let said = log(&report, "setup");
    assert!(
        said.contains(
            "force_cloud is set, so watchdog runs in its forced form and every other job in its \
             default form"
        ),
        "{said}"
    );
    assert!(
        !said.contains("every job runs in its default form"),
        "{said}"
    );
}

/// With no `forced` form, the place step says every job runs in its default form.
#[test]
fn a_forced_pipeline_with_no_forced_form_says_every_job_is_default() {
    let config = CONFIG.replace(
        "        placements:\n          forced:\n            steps:\n              - run: { name: Watch, command: echo nothing to watch }\n",
        "",
    );
    assert_ne!(config, CONFIG);
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config)
        .write("tests/test.txt", "test\n");
    repo.generate();
    let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    assert!(
        setup.contains("echo \"force_cloud is set, so every job runs in its default form\""),
        "{setup}"
    );
}

/// Without the parameter the watchdog runs as written when a job is placed, and is left out when
/// none is, even when the command names its `forced` form.
#[test]
fn an_unforced_pipeline_is_unchanged() {
    let (repo, sha) = fixture("test=home\n");
    let report = run(&repo, &sha, false);
    assert!(log(&report, "test").contains("test at home"), "{report}");
    assert!(
        log(&report, "watchdog").contains("watching [test]"),
        "{report}"
    );
    for placements in ["", "watchdog=forced\n"] {
        let (repo, sha) = fixture(placements);
        let report = run(&repo, &sha, false);
        assert!(log(&report, "test").contains("test on cloud"), "{report}");
        assert!(
            !ran(&report).contains(&"watchdog".to_string()),
            "{placements}: {report}"
        );
    }
}

/// The forced form skips on its own pass, never on the job's.
#[test]
fn the_forced_form_has_a_hash_of_its_own() {
    let hash = |args: &[&str]| {
        let (repo, _) = fixture("");
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "watchdog"])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };
    assert_ne!(hash(&[]), hash(&["--placement", "forced"]));
}
