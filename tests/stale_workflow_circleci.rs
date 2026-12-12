//! #671 on CircleCI: a `.circleci/` config not regenerated after `.cigen/` changed runs the job
//! as it was generated. Its setup job sees the definition digest differ, says so in its output,
//! and runs the job without recording a pass a later run uses. A job whose definition didn't
//! change skips as before. (`stale_workflow.rs` is the same on GitHub Actions.)

mod support;

use cigen_mockci::{Event, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

fn config(command: &str) -> String {
    format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: \
         cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - run: {{ \
         name: Run tests, command: '{command}' }}\n      other:\n        image: \
         cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - run: {{ \
         name: Run other, command: 'echo other' }}\n"
    )
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

/// Runs the pipeline on `repo`'s `HEAD`: whether `test` and `other` ran.
fn run(repo: &FixtureRepo, sim: &mut Simulator, message: &str) -> (bool, bool, PipelineReport) {
    let sha = repo.commit(message);
    let push = Event::Push {
        branch: "main".into(),
        sha,
    };
    let report = sim.run_circleci(&push).expect("run the pipeline");
    (report.ran("test"), report.ran("other"), report)
}

/// Every step's log in the pipeline, the setup job's included.
fn logs(report: &PipelineReport) -> String {
    (report.setup.iter().chain(report.workflows.values()))
        .flat_map(|run| run.jobs.values())
        .flat_map(|job| job.steps.iter())
        .map(|step| step.log.as_str())
        .collect()
}

#[test]
fn a_command_changed_without_regenerating_runs_the_job_until_it_passes_as_generated() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("echo one"))
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let (test, other, report) = run(&repo, &mut sim, "initial");
    assert!(test && other, "the first run runs both\n{report}");
    let (test, other, report) = run(&repo, &mut sim, "nothing changed");
    assert!(!test && !other, "nothing changed, both skip\n{report}");

    repo.write(".cigen/config.yml", &config("echo two"));
    let (test, other, report) = run(&repo, &mut sim, "config changed, not regenerated");
    assert!(test, "a stale config runs the job\n{report}");
    assert!(
        !other,
        "a job whose definition didn't change still skips\n{report}"
    );
    let said = logs(&report);
    assert!(said.contains("run `cigen generate`"), "{said}");

    repo.generate();
    let (test, other, report) = run(&repo, &mut sim, "regenerated");
    assert!(
        test,
        "the stale run recorded no pass, so the new definition runs\n{report}"
    );
    assert!(!other, "{report}");
    let (test, _, report) = run(&repo, &mut sim, "regenerated again");
    assert!(!test, "the new definition's pass counts\n{report}");
}

/// `test` needs `build`.
fn needs_config(build: &str) -> String {
    format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: \
         cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - run: {{ \
         name: Run build, command: '{build}' }}\n      test:\n        image: cimg/base:current\n        \
         needs: build\n        inputs: ['src/**']\n        steps:\n          - run: {{ name: Run \
         tests, command: 'echo test' }}\n"
    )
}

/// A job that needs a stale job ran against the need's old commands, so it records no pass a
/// later run uses either.
#[test]
fn a_job_that_needs_a_stale_job_records_no_pass_either() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &needs_config("echo one"))
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let mut step = |message: &str| {
        let sha = repo.commit(message);
        let push = Event::Push {
            branch: "main".into(),
            sha,
        };
        let report = sim.run_circleci(&push).expect("run the pipeline");
        ([report.ran("build"), report.ran("test")], report)
    };
    let (ran, report) = step("initial");
    assert_eq!(ran, [true, true], "{report}");
    let (ran, report) = step("nothing changed");
    assert_eq!(ran, [false, false], "{report}");
    repo.write(".cigen/config.yml", &needs_config("echo two"));
    let (ran, report) = step("build changed, not regenerated");
    assert_eq!(ran, [true, true], "{report}");
    repo.generate();
    let (ran, report) = step("regenerated");
    assert_eq!(
        ran,
        [true, true],
        "test last ran against the old build, so it runs again\n{report}"
    );
    let (ran, report) = step("regenerated again");
    assert_eq!(ran, [false, false], "{report}");
}
