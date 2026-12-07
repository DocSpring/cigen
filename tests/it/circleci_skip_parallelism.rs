//! A CircleCI job with `parallelism` records its pass through a recorder job,
//! `cigen_record_<job>`, which requires it, so it runs only when every container succeeded. The
//! recorder hashes the job from a fresh checkout and saves the pass under the key the setup job
//! looks up. `cigen plan` leaves the recorder out with its job, and the gate doesn't check it.

use crate::support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const BUILD: &str = "image: cimg/base:current\ninputs: \"src/**/*\"\nsteps:\n  - run:\n      name: Build\n      command: sh src/build.sh\n";
/// Runs in two containers; `tests/test.sh` fails on the node it names.
const TEST: &str = "image: cimg/base:current\nneeds: build\ninputs:\n  - \"src/**/*\"\n  - \"tests/**/*\"\ncircleci:\n  parallelism: 2\nsteps:\n  - run:\n      name: Run tests\n      command: sh tests/test.sh\n";
const PASSING: &str = "echo \"testing on node $CIRCLE_NODE_INDEX\"\n";
const NODE_1_FAILS: &str =
    "echo \"testing on node $CIRCLE_NODE_INDEX\"\n[ \"$CIRCLE_NODE_INDEX\" != 1 ]\n";

fn fixture(test: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/build.yml", BUILD)
        .write(".cigen/workflows/ci/jobs/test.yml", test)
        .write("src/build.sh", "echo building\n")
        .write("tests/test.sh", PASSING)
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

fn gate(report: &PipelineReport) -> Outcome {
    report.job("cigen_gate").result
}

/// The key the setup job looked `job`'s pass up under first (its own branch's), as rendered.
fn looked_up(report: &PipelineReport, job: &str) -> String {
    let prefix = format!("cigen-pass-v2-{job}-");
    let event = report
        .job("setup")
        .cache_events
        .iter()
        .find(|event| event.action == "restore" && event.key.starts_with(&prefix))
        .unwrap_or_else(|| panic!("the setup job didn't look up {job}: {report}"));
    event.key.split(' ').next().unwrap().to_string()
}

/// The key `job`'s pass was saved under by `by`, as rendered.
fn saved(report: &PipelineReport, by: &str, job: &str) -> String {
    let prefix = format!("cigen-pass-v2-{job}-");
    let event = report
        .job(by)
        .cache_events
        .iter()
        .find(|event| event.action == "save" && event.key.starts_with(&prefix))
        .unwrap_or_else(|| panic!("{by} saved no pass for {job}: {report}"));
    assert_eq!(event.result, "saved", "{report}");
    event.key.clone()
}

#[test]
fn every_container_passing_records_one_pass_that_skips_the_job_and_its_recorder() {
    let repo = fixture(TEST);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");

    let report = run(&mut sim, &first);
    assert_eq!(gate(&report), Outcome::Success, "{report}");
    assert!(
        report.ran("test") && report.ran("cigen_record_test"),
        "{report}"
    );
    // The job needs `build`, so its hash covers build's: the recorder must still save exactly
    // the key the setup job looks up.
    assert_eq!(
        saved(&report, "cigen_record_test", "test"),
        looked_up(&report, "test"),
        "{report}"
    );
    let test = report.job("test");
    assert!(
        test.steps
            .iter()
            .all(|step| !step.name.starts_with("Record pass")),
        "a container never records the job's pass itself: {report}"
    );

    let report = run(&mut sim, &first);
    assert_eq!(gate(&report), Outcome::Success, "{report}");
    assert!(!report.ran("test"), "{report}");
    assert!(
        report
            .workflows
            .values()
            .all(|run| !run.jobs.contains_key("cigen_record_test")),
        "the recorder leaves with its job: {report}"
    );
}

#[test]
fn a_changed_input_runs_the_job_and_its_recorder_again() {
    let repo = fixture(TEST);
    let mut sim = simulator(&repo);
    run(&mut sim, &repo.commit("initial"));

    repo.write(
        "tests/test.sh",
        "echo \"testing more on $CIRCLE_NODE_INDEX\"\n",
    );
    let changed = repo.commit("change the tests");
    let report = run(&mut sim, &changed);
    assert!(
        report.ran("test") && report.ran("cigen_record_test"),
        "{report}"
    );

    let report = run(&mut sim, &changed);
    assert!(!report.ran("test"), "{report}");
}

#[test]
fn one_failed_container_records_nothing() {
    let repo = fixture(TEST);
    repo.write("tests/test.sh", NODE_1_FAILS);
    let mut sim = simulator(&repo);
    let broken = repo.commit("node 1 fails");

    for _ in 0..2 {
        let report = run(&mut sim, &broken);
        assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
        assert!(!report.ran("cigen_record_test"), "{report}");
        assert_eq!(gate(&report), Outcome::Failure, "{report}");
    }
}

#[test]
fn a_failed_recorder_leaves_no_pass_and_the_gate_ignores_it() {
    let repo = fixture(TEST);
    // Break the recorder before it saves: a recorder that fails for any reason (it couldn't
    // install cigen or hash) must leave nothing a later pipeline would trust.
    let main = repo.path().join(".circleci/main.yml");
    let mut config: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(&main).unwrap()).unwrap();
    let steps = config["jobs"]["cigen_record_test"]["steps"]
        .as_sequence_mut()
        .expect("the recorder's steps");
    let at = steps
        .iter()
        .position(|step| step.get("save_cache").is_some())
        .expect("the recorder saves its pass");
    steps.insert(
        at,
        serde_yaml::from_str("run: { name: Break, command: exit 1 }").unwrap(),
    );
    std::fs::write(&main, serde_yaml::to_string(&config).unwrap()).unwrap();
    let mut sim = simulator(&repo);
    let first = repo.commit("a recorder that fails");

    for _ in 0..2 {
        let report = run(&mut sim, &first);
        assert_eq!(
            report.job("cigen_record_test").result,
            Outcome::Failure,
            "{report}"
        );
        assert_eq!(gate(&report), Outcome::Success, "{report}");
        assert!(report.ran("test"), "no pass was recorded: {report}");
    }
}

#[test]
fn a_job_that_needs_a_matrix_job_records_the_key_the_setup_job_looks_up() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/build.yml",
            "image: cimg/base:current\nmatrix:\n  os: [linux, mac]\ninputs: \"src/**/*\"\nsteps:\n  - run: echo build ${{ matrix.os }}\n",
        )
        .write(".cigen/workflows/ci/jobs/test.yml", TEST)
        .write("src/build.sh", "echo building\n")
        .write("tests/test.sh", PASSING)
        .generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");

    let report = run(&mut sim, &first);
    assert_eq!(gate(&report), Outcome::Success, "{report}");
    assert_eq!(
        saved(&report, "cigen_record_test", "test"),
        looked_up(&report, "test"),
        "{report}"
    );
    let report = run(&mut sim, &first);
    assert!(!report.ran("test"), "{report}");
}

/// The recorder hashes with the values the job uses, as the job's hash step and the setup job
/// do, so it saves the key the setup job looks up and the job skips on its pass.
#[test]
fn a_job_that_uses_a_pipeline_value_records_with_it_and_skips() {
    let repo = fixture(&TEST.replace(
        "command: sh tests/test.sh",
        "command: echo << pipeline.git.branch >> && sh tests/test.sh",
    ));
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    assert!(main.contains("cigen_record_test"), "{main}");
    assert!(
        main.contains("--pipeline-value \"pipeline.git.branch="),
        "{main}"
    );
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let report = run(&mut sim, &first);
    assert_eq!(gate(&report), Outcome::Success, "{report}");
    assert!(report.ran("test"), "{report}");
    assert_eq!(
        saved(&report, "cigen_record_test", "test"),
        looked_up(&report, "test"),
        "{report}"
    );
    let report = run(&mut sim, &first);
    assert_eq!(gate(&report), Outcome::Success, "{report}");
    assert!(!report.ran("test"), "{report}");
}

#[test]
fn a_fork_build_records_nothing() {
    let repo = fixture(TEST);
    let mut sim = simulator(&repo);
    sim.runner_env("CIRCLE_PR_USERNAME", "someone-else");
    sim.runner_env("CIRCLE_PR_REPONAME", "fork");
    let first = repo.commit("initial");
    for _ in 0..2 {
        let report = run(&mut sim, &first);
        assert!(report.ran("test"), "{report}");
        assert!(
            report
                .job("cigen_record_test")
                .step("Mark pass")
                .log
                .contains("A fork build records no pass"),
            "{report}"
        );
    }
}
