//! On CircleCI each instance of a cigen `matrix:` job skips on its own: the instance's hash step
//! and the setup job's `cigen plan` both pass its entry to `--matrix`, so each instance has its
//! own hash, pass key and pass, as on GitHub Actions.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const BUILD: &str = "image: cimg/base:current\nmatrix:\n  os: [linux, mac]\ninputs: \"src/${{ matrix.os }}/**\"\nsteps:\n  - run: sh src/${{ matrix.os }}/build.sh\n";
const TEST: &str = "image: cimg/base:current\nneeds: build\ninputs: \"tests/**\"\nsteps:\n  - run: sh tests/test.sh\n";

/// The matrix job `build`, and `test`, which needs it.
fn fixture(build: &str) -> FixtureRepo {
    let repo = alone(build);
    repo.write(".cigen/workflows/ci/jobs/test.yml", TEST)
        .generate();
    repo
}

/// The matrix job `build` on its own, so nothing that runs keeps an instance that passed.
fn alone(build: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/build.yml", build)
        .write("src/linux/build.sh", "echo linux\n")
        .write("src/mac/build.sh", "echo mac\n")
        .write("src/windows/build.sh", "echo windows\n")
        .write("tests/test.sh", "echo testing\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    sim
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

/// The rendered keys the setup job looked `job`'s pass up under.
fn looked_up(report: &PipelineReport, job: &str) -> Vec<String> {
    let prefix = format!("cigen-pass-v2-{job}-");
    let event = report
        .job("setup")
        .cache_events
        .iter()
        .find(|event| event.action == "restore" && event.key.starts_with(&prefix))
        .unwrap_or_else(|| panic!("the setup job didn't look up {job}: {report}"));
    event.key.split(' ').map(str::to_string).collect()
}

/// The rendered key `job` saved its pass under.
fn saved(report: &PipelineReport, job: &str) -> String {
    let prefix = format!("cigen-pass-v2-{job}-");
    let event = report
        .job(job)
        .cache_events
        .iter()
        .find(|event| event.action == "save" && event.key.starts_with(&prefix))
        .unwrap_or_else(|| panic!("{job} saved no pass: {report}"));
    assert_eq!(event.result, "saved", "{report}");
    event.key.clone()
}

#[test]
fn each_instance_saves_the_key_the_setup_job_looks_up_and_keys_differ() {
    let repo = fixture(BUILD);
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &repo.commit("initial"));
    let linux = saved(&report, "build-linux");
    let mac = saved(&report, "build-mac");
    for (job, key) in [("build-linux", &linux), ("build-mac", &mac)] {
        let keys = looked_up(&report, job);
        assert_eq!(&keys[0], key, "{report}");
        // Branch-scoped v2 keys: this branch's, then main's.
        assert!(key.ends_with("-branch:main:"), "{key}");
        assert!(
            keys.iter()
                .all(|k| k.starts_with(&format!("cigen-pass-v2-{job}-")))
        );
    }
    let checksum = |key: &str, job: &str| {
        key.trim_start_matches(&format!("cigen-pass-v2-{job}-"))
            .to_string()
    };
    assert_ne!(
        checksum(&linux, "build-linux"),
        checksum(&mac, "build-mac"),
        "each instance hashes its own entry"
    );
}

#[test]
fn an_unchanged_tree_skips_every_instance_and_one_changed_input_reruns_only_its_instance() {
    let repo = alone(BUILD);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    run(&mut sim, &first);

    let report = run(&mut sim, &first);
    assert!(
        !report.ran("build-linux") && !report.ran("build-mac"),
        "{report}"
    );

    repo.write("src/linux/build.sh", "echo linux again\n");
    let changed = repo.commit("change linux's input");
    let report = run(&mut sim, &changed);
    assert!(report.ran("build-linux"), "{report}");
    assert!(!report.ran("build-mac"), "{report}");

    let report = run(&mut sim, &changed);
    assert!(
        !report.ran("build-linux") && !report.ran("build-mac"),
        "{report}"
    );
}

#[test]
fn a_job_that_needs_the_matrix_job_reruns_when_one_instance_does_and_keeps_them_all() {
    let repo = fixture(BUILD);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    run(&mut sim, &first);
    let report = run(&mut sim, &first);
    for job in ["build-linux", "build-mac", "test"] {
        assert!(!report.ran(job), "{job}: {report}");
    }

    repo.write("src/linux/build.sh", "echo linux again\n");
    let report = run(&mut sim, &repo.commit("change linux's input"));
    assert!(
        report.ran("test"),
        "test's hash covers every instance: {report}"
    );
    assert!(
        report.ran("build-linux") && report.ran("build-mac"),
        "test runs, so it keeps every instance it needs: {report}"
    );
}

#[test]
fn changing_one_matrix_value_reruns_only_that_instance() {
    let repo = alone(BUILD);
    let mut sim = simulator(&repo);
    run(&mut sim, &repo.commit("initial"));

    // `mac` becomes `windows`: a new instance with its own entry and inputs. `linux` is as it was.
    repo.write(
        ".cigen/workflows/ci/jobs/build.yml",
        &BUILD.replace("[linux, mac]", "[linux, windows]"),
    )
    .generate();
    let changed = repo.commit("mac becomes windows");
    let report = run(&mut sim, &changed);
    assert!(report.ran("build-windows"), "{report}");
    assert!(!report.ran("build-linux"), "{report}");
}

#[test]
fn a_parallel_instance_records_through_its_recorder() {
    let build = BUILD.replace("inputs:", "circleci:\n  parallelism: 2\ninputs:");
    let repo = alone(&build);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let report = run(&mut sim, &first);
    assert!(report.ran("cigen_record_build-linux"), "{report}");
    let report = run(&mut sim, &first);
    assert!(
        !report.ran("build-linux") && !report.ran("build-mac"),
        "{report}"
    );
}

/// Two instances whose inputs are the same files still get different keys: the entry alone
/// must tell them apart, or one instance's pass would let the other skip.
#[test]
fn instances_with_the_same_inputs_get_different_keys() {
    let build = BUILD.replace("\"src/${{ matrix.os }}/**\"", "\"src/**\"");
    let repo = alone(&build);
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &repo.commit("initial"));
    let linux = saved(&report, "build-linux");
    let mac = saved(&report, "build-mac");
    assert_ne!(
        linux.trim_start_matches("cigen-pass-v2-build-linux-"),
        mac.trim_start_matches("cigen-pass-v2-build-mac-"),
        "{report}"
    );
    assert_eq!(looked_up(&report, "build-linux")[0], linux, "{report}");
    assert_eq!(looked_up(&report, "build-mac")[0], mac, "{report}");
}

/// Typed matrix values (a boolean, an integer) reach the setup job's `cigen plan --matrix` and
/// the instance's `cigen hash --matrix` as the same JSON, so each instance skips on its own pass.
#[test]
fn typed_matrix_values_hash_the_same_in_the_setup_job_and_the_instance() {
    let build = "image: cimg/base:current\nmatrix:\n  debug: [true, false]\n  level: [1]\ninputs: \"src/**\"\nsteps:\n  - run: echo debug ${{ matrix.debug }} level ${{ matrix.level }}\n";
    let repo = alone(build);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let report = run(&mut sim, &first);
    let instances: Vec<String> = report
        .workflows
        .values()
        .flat_map(|run| run.jobs.keys())
        .filter(|name| name.starts_with("build-"))
        .cloned()
        .collect();
    assert_eq!(instances.len(), 2, "{report}");
    for job in &instances {
        assert_eq!(
            looked_up(&report, job)[0],
            saved(&report, job),
            "{job}: {report}"
        );
    }
    let report = run(&mut sim, &first);
    for job in &instances {
        assert!(!report.ran(job), "{job}: {report}");
    }
}

/// A matrix value holding `<<` (a CircleCI pipeline tag, or a bare `<<`) that no step uses
/// reaches `--matrix` escaped as `\<<`, so CircleCI leaves it as written and the instance
/// hashes, records and skips like any other.
#[test]
fn a_matrix_value_with_a_pipeline_tag_or_a_bare_double_angle_still_skips() {
    for value in ["'<< pipeline.git.branch >>'", "'x >> y << z'"] {
        let build = format!(
            "image: cimg/base:current\nmatrix:\n  v: [{value}, plain]\ninputs: \"src/**\"\nsteps:\n  - run: echo built\n"
        );
        let repo = alone(&build);
        let mut sim = simulator(&repo);
        let first = repo.commit("initial");
        let report = run(&mut sim, &first);
        let instances: Vec<String> = report
            .workflows
            .values()
            .flat_map(|run| run.jobs.keys())
            .filter(|name| name.starts_with("build-"))
            .cloned()
            .collect();
        assert_eq!(instances.len(), 2, "{value}: {report}");
        for job in &instances {
            assert_eq!(
                looked_up(&report, job)[0],
                saved(&report, job),
                "{value} {job}: {report}"
            );
        }
        let report = run(&mut sim, &first);
        for job in &instances {
            assert!(!report.ran(job), "{value} {job}: {report}");
        }
    }
}
