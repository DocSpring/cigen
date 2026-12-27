//! Placements end to end in mockci (#863): the setup job runs the project's command, and each job
//! it places runs in its form while the rest run as written. A command that fails or prints
//! nonsense, or the force parameter, leaves every job in its default form. A `when_placed` job
//! runs only when a job was placed. Each form skips on its own pass, never on the other's.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

/// `test` and `lint` each have a `home` form (`test` runs on two containers as written, with a
/// recorder, and on one at home), which the command reads from `placements.txt`.
/// `watchdog` runs only when a job is placed under `home`.
const CONFIG: &str = "provider: circleci
placements:
  command: ./place-jobs
  force_default: force_default_form
workflows:
  ci:
    jobs:
      compile:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Compile, command: cat src/main.txt }
      test:
        image: cimg/base:current
        needs: [compile]
        inputs: ['tests/**']
        circleci: { resource_class: large, parallelism: 2 }
        steps:
          - run: { name: Test, command: echo test on cloud }
        placements:
          home:
            needs: []
            circleci: { resource_class: small }
            steps:
              - run: { name: Test, command: echo test at home }
      lint:
        image: cimg/base:current
        inputs: ['tests/**']
        steps:
          - run: { name: Lint, command: echo lint on cloud }
        placements:
          home:
            steps:
              - run: { name: Lint, command: echo lint at home }
      watchdog:
        image: cimg/base:current
        when_placed: [home]
        steps:
          - run: { name: Watch, command: 'echo \"watching [$CIGEN_PLACED_JOBS]\"' }
";

/// The command: the lines of `placements.txt`, failing when `fail` exists.
const PLACE_JOBS: &str = "#!/bin/sh\ncat placements.txt\n[ ! -e fail ]\n";

fn fixture(placements: &str) -> (FixtureRepo, String) {
    fixture_with(CONFIG, placements)
}

fn fixture_with(config: &str, placements: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/main.txt", "main\n")
        .write("tests/test.txt", "test\n")
        .write("place-jobs", PLACE_JOBS)
        .write("placements.txt", placements);
    make_executable(&repo.path().join("place-jobs"));
    repo.generate();
    let sha = repo.commit("initial");
    (repo, sha)
}

fn make_executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_RUST_DIST_URL", &support::rust_dist_url())
        .runner_env("CIGEN_NODE_DIST_URL", &support::node_dist_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

type Report = cigen_mockci::PipelineReport;

fn run(sim: &mut Simulator, sha: &str, force: bool) -> Report {
    let mut parameters = serde_json::Map::new();
    if force {
        parameters.insert("force_default_form".into(), true.into());
    }
    let report = sim
        .run_circleci_with(&push(sha), parameters)
        .expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

/// The jobs that ran in the workflow.
fn ran(report: &Report) -> Vec<String> {
    report.workflows["ci"].jobs.keys().cloned().collect()
}

/// Every step log of `job`, joined.
fn log(report: &Report, job: &str) -> String {
    (report.job(job).steps.iter())
        .map(|step| step.log.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// `test` runs in its `home` form and `lint` as written; `watchdog` runs, told `test` was placed.
#[test]
fn one_job_runs_at_home_and_one_on_cloud() {
    let (repo, sha) = fixture("test=home\n");
    let report = run(&mut simulator(&repo), &sha, false);
    assert!(log(&report, "test").contains("test at home"), "{report}");
    assert!(log(&report, "lint").contains("lint on cloud"), "{report}");
    assert!(
        log(&report, "watchdog").contains("watching [test]"),
        "{report}"
    );
    // Its recorder ran once per job: the form's pass is recorded under its own hash.
    assert!(
        !ran(&report).iter().any(|job| job.contains("__")),
        "{report}"
    );
}

/// Both placed: the watchdog hears both, sorted.
#[test]
fn the_watchdog_hears_every_placed_job() {
    let (repo, sha) = fixture("test=home\nlint=home\n");
    let report = run(&mut simulator(&repo), &sha, false);
    assert!(log(&report, "lint").contains("lint at home"), "{report}");
    assert!(
        log(&report, "watchdog").contains("watching [lint test]"),
        "{report}"
    );
}

/// A placed job the plan skips runs nowhere, so `CIGEN_PLACED_JOBS` never names it (#1074): the
/// watchdog hears only the placed jobs that run, and with none left it's left out.
#[test]
fn the_watchdog_never_hears_a_placed_job_that_skips() {
    let (repo, sha) = fixture("test=home\n");
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &sha, false);
    assert!(log(&report, "test").contains("test at home"), "{report}");
    // `test` skips on its pass at home, and `lint` runs at home for the first time.
    repo.write("placements.txt", "test=home\nlint=home\n");
    let sha = repo.commit("place lint too");
    let report = run(&mut sim, &sha, false);
    assert!(!ran(&report).contains(&"test".to_string()), "{report}");
    assert!(log(&report, "lint").contains("lint at home"), "{report}");
    assert!(
        log(&report, "watchdog").contains("watching [lint]"),
        "{report}"
    );
    // Both skip: no placed job runs, so neither does the watchdog.
    let report = run(&mut sim, &sha, false);
    for job in ["test", "lint", "watchdog"] {
        assert!(!ran(&report).contains(&job.to_string()), "{job}: {report}");
    }
}

/// The force parameter, a failing command and lines naming no form each leave every job as
/// written, and the watchdog out, with the gate green.
#[test]
fn bad_choices_fall_back_to_the_default_forms() {
    for (case, placements, fail, force) in [
        ("forced", "test=home\n", false, true),
        ("failing command", "test=home\n", true, false),
        ("nonsense", "test=away\nlint\n=home\n", false, false),
        ("nothing", "", false, false),
    ] {
        let (repo, mut sha) = fixture(placements);
        if fail {
            repo.write("fail", "");
            sha = repo.commit("fail");
        }
        let report = run(&mut simulator(&repo), &sha, force);
        assert!(
            log(&report, "test").contains("test on cloud"),
            "{case}: {report}"
        );
        assert!(
            !ran(&report).contains(&"watchdog".to_string()),
            "{case}: {report}"
        );
    }
}

/// A pass under one placement never skips the job under the other, whichever ran first, and
/// each form then skips on its own pass.
#[test]
fn each_form_skips_only_on_its_own_pass() {
    for (first, second) in [(false, true), (true, false)] {
        let (repo, sha) = fixture("test=home\n");
        let mut sim = simulator(&repo);
        let wanted = |force: bool| {
            if force {
                "test on cloud"
            } else {
                "test at home"
            }
        };
        let report = run(&mut sim, &sha, first);
        assert!(log(&report, "test").contains(wanted(first)), "{report}");
        // The same inputs under the other placement: the first pass doesn't count.
        let report = run(&mut sim, &sha, second);
        assert!(log(&report, "test").contains(wanted(second)), "{report}");
        for force in [first, second] {
            let report = run(&mut sim, &sha, force);
            assert!(!ran(&report).contains(&"test".to_string()), "{report}");
        }
    }
}

/// With `skip_cache`, every job runs, and the placed ones still in their forms.
#[test]
fn every_job_runs_placed_with_skip_cache() {
    let (repo, sha) = fixture("test=home\n");
    let mut sim = simulator(&repo);
    run(&mut sim, &sha, false);
    let mut parameters = serde_json::Map::new();
    parameters.insert("skip_cache".into(), true.into());
    let report = sim.run_circleci_with(&push(&sha), parameters).unwrap();
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    assert!(log(&report, "test").contains("test at home"), "{report}");
    assert!(
        log(&report, "watchdog").contains("watching [test]"),
        "{report}"
    );
}

/// A value YAML 1.1 reads as a boolean (`'no'`, quoted in the generated file) stays quoted in the
/// config the setup job continues with jobs placed, so CircleCI reads the string, and the plan
/// that skips passed jobs still works.
#[test]
fn a_placed_pipeline_keeps_yaml_11_strings_quoted() {
    let config = CONFIG.replace(
        "          - run: { name: Lint, command: echo lint on cloud }",
        "          - run: { name: Lint, command: 'echo \"lint on cloud, strict=$STRICT\"', environment: { STRICT: 'no' } }",
    );
    let (repo, sha) = fixture_with(&config, "test=home\n");
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &sha, false);
    assert!(log(&report, "test").contains("test at home"), "{report}");
    assert!(
        log(&report, "lint").contains("lint on cloud, strict=no"),
        "{report}"
    );
    let report = run(&mut sim, &sha, false);
    assert!(!ran(&report).contains(&"lint".to_string()), "{report}");
    assert!(!ran(&report).contains(&"test".to_string()), "{report}");
}

/// A job with a `home` form and a stand-in (`when_skipped:`, #573): placed and run, it has no
/// stand-in; placed and skipped on its form's pass, its one stand-in reports in its place.
#[test]
fn a_placed_job_that_skips_reports_through_its_stand_in() {
    let config = CONFIG.replace(
        "              - run: { name: Lint, command: echo lint at home }\n",
        "              - run: { name: Lint, command: echo lint at home }\n        when_skipped:\n          steps:\n            - run: { name: Report, command: echo lint skipped }\n",
    );
    assert!(config.contains("when_skipped"), "{config}");
    let (repo, sha) = fixture_with(&config, "lint=home\n");
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &sha, false);
    assert!(log(&report, "lint").contains("lint at home"), "{report}");
    assert!(
        !ran(&report).contains(&"cigen_skipped_lint".to_string()),
        "{report}"
    );
    let report = run(&mut sim, &sha, false);
    assert!(!ran(&report).contains(&"lint".to_string()), "{report}");
    assert!(
        log(&report, "cigen_skipped_lint").contains("lint skipped"),
        "{report}"
    );
}

/// A placements command the shell couldn't run at all is a config error: 127 when it or its
/// interpreter isn't found (`/usr/bin/env: 'ruby'` on an image without Ruby), 126 when it isn't
/// executable. The setup job fails, naming the setup image, where a command that ran and failed
/// only warns (`bad_choices_fall_back_to_the_default_forms`).
#[test]
fn a_placements_command_that_couldnt_run_fails_the_setup_job() {
    for (case, script, executable, code) in [
        (
            "missing interpreter",
            "#!/usr/bin/env cigen-no-such-interpreter\nprint('test=home')\n",
            true,
            127,
        ),
        ("not executable", PLACE_JOBS, false, 126),
    ] {
        let (repo, _) = fixture("test=home\n");
        repo.write("place-jobs", script);
        if executable {
            make_executable(&repo.path().join("place-jobs"));
        } else {
            use std::os::unix::fs::PermissionsExt;
            let path = repo.path().join("place-jobs");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let sha = repo.commit(case);
        let report = simulator(&repo)
            .run_circleci_with(&push(&sha), serde_json::Map::new())
            .expect("run the pipeline");
        let setup = report.job("setup");
        assert_eq!(setup.result, Outcome::Failure, "{case}: {report}");
        let text = log(&report, "setup");
        assert!(
            text.contains(&format!("couldn't run (exit {code})")),
            "{case}: {text}"
        );
        assert!(
            text.contains("the placements command couldn't run on the setup image, cimg/base"),
            "{case}: {text}"
        );
    }
}
