//! #671: a generated workflow not regenerated after its config changed runs the job as it was
//! generated, while `cigen hash` reads the config as it is now. Its pass, recorded under the new
//! definition's hash, made the job skip once the workflow was regenerated, so the new definition
//! never ran. Each job now carries its definition digest: a stale one runs, with a warning, and
//! records no pass a later run uses. A job whose definition didn't change skips as before.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

const OTHER_STEP: &str = "Run other";

/// A `.cigen/` config whose `test` job runs `command`, beside an `other` job.
fn yaml_config(mode: &str, command: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    skip: {mode}\n    jobs:\n      test:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: {{ \
         name: Run tests, command: '{command}' }}\n      other:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: {{ name: Run other, command: \
         'echo other' }}\n"
    )
}

/// Runs `repo`'s workflow on its `HEAD`, returning whether `test` and `other` did their work.
fn run(repo: &FixtureRepo, sim: &mut Simulator, message: &str) -> (bool, bool, RunReport) {
    let sha = repo.commit(message);
    let report = sim.run(WORKFLOW, &push(&sha)).unwrap();
    (
        ran(&report, "test", TEST_STEP),
        ran(&report, "other", OTHER_STEP),
        report,
    )
}

/// Whether `job` ran `step`: a job the planner skips runs no step at all.
fn ran(report: &RunReport, job: &str, step: &str) -> bool {
    let job = report.job(job);
    job.result != Outcome::Skipped && job.ran(step)
}

/// Every step's log in `report`, the planner's included.
fn logs(report: &RunReport) -> String {
    (report.jobs.values())
        .flat_map(|job| job.steps.iter())
        .map(|step| step.log.as_str())
        .collect()
}

/// Runs the scenario: `edit` changes `test`'s definition in the config without regenerating,
/// then the workflow is regenerated. `test` must run both times; `other` skips once it passed.
fn stale_then_regenerated(mode: &str, repo: &FixtureRepo, edit: &dyn Fn(&FixtureRepo)) {
    let mut sim = simulator(repo);
    let (test, other, report) = run(repo, &mut sim, "initial");
    assert!(test && other, "{mode}: the first run runs both\n{report}");
    let (test, other, report) = run(repo, &mut sim, "nothing changed");
    assert!(
        !test && !other,
        "{mode}: nothing changed, both skip\n{report}"
    );

    edit(repo);
    let (test, other, report) = run(repo, &mut sim, "config changed, not regenerated");
    assert!(test, "{mode}: a stale workflow runs the job\n{report}");
    assert!(
        !other,
        "{mode}: a job whose definition didn't change still skips\n{report}"
    );
    let said = logs(&report);
    assert!(said.contains("run `cigen generate`"), "{mode}: {said}");

    repo.generate();
    let (test, other, report) = run(repo, &mut sim, "regenerated");
    assert!(
        test,
        "{mode}: the stale run recorded no pass, so the new definition runs\n{report}"
    );
    assert!(!other, "{mode}: {report}");
    let (test, _, report) = run(repo, &mut sim, "regenerated again");
    assert!(!test, "{mode}: the new definition's pass counts\n{report}");
}

/// An in-job `test` checks its pass through cigen's skip actions (#628), whose hash step runs
/// the `hash-args` the `skip-start` step passes: the definition digest must be among them, or
/// the stale scenario above would skip on a pass recorded under the new definition.
fn assert_skip_start_passes_the_digest(repo: &FixtureRepo) {
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["test"]["steps"].as_sequence().unwrap();
    let start = (steps.iter())
        .find(|step| step["uses"].as_str() == Some("./.github/cigen/skip-start"))
        .unwrap_or_else(|| panic!("test uses skip-start\n{text}"));
    let args = start["with"]["hash-args"].as_str().unwrap();
    assert!(args.contains(" --definition-digest "), "{args}");
}

#[test]
fn a_command_changed_without_regenerating_runs_the_job_until_it_passes_as_generated() {
    for mode in ["in_job", "planner"] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &yaml_config(mode, "echo one"))
            .write("src/lib.rs", "pub fn one() {}\n")
            .generate();
        if mode == "in_job" {
            assert_skip_start_passes_the_digest(&repo);
        }
        stale_then_regenerated(mode, &repo, &|repo| {
            repo.write(".cigen/config.yml", &yaml_config(mode, "echo two"));
        });
    }
}

/// A `.star` script builds the jobs, `test`'s command from a data file no job lists as an input.
const JOBS: &str = r#"
command = yaml.decode(repo.read("ci/test.yml"))["command"]
cigen.job("ci", "test", image = "rust:latest", inputs = ["src/**"],
          steps = [{"run": {"name": "Run tests", "command": command}}])
cigen.job("ci", "other", image = "rust:latest", inputs = ["src/**"],
          steps = [{"run": {"name": "Run other", "command": "echo other"}}])
"#;

#[test]
fn a_data_file_a_star_script_reads_changed_without_regenerating_runs_the_job() {
    for mode in ["in_job", "planner"] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!("provider: github\nworkflows:\n  ci:\n    skip: {mode}\n"),
        )
        .write(".cigen/jobs.star", JOBS)
        .write("ci/test.yml", "command: echo one\n")
        .write("src/lib.rs", "pub fn one() {}\n");
        // `repo.read` reads only what git tracks.
        repo.commit("the data file");
        repo.generate();
        stale_then_regenerated(mode, &repo, &|repo| {
            repo.write("ci/test.yml", "command: echo two\n");
        });
    }
}

/// `test` needs `build`; `other` needs nothing.
fn needs_config(mode: &str, build: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    skip: {mode}\n    jobs:\n      build:\n        \
         image: rust:latest\n        inputs: ['src/**']\n        steps:\n          - run: {{ \
         name: Run build, command: '{build}' }}\n      test:\n        image: rust:latest\n        \
         needs: build\n        inputs: ['src/**']\n        steps:\n          - run: {{ name: Run \
         tests, command: 'echo test' }}\n      other:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: {{ name: Run other, command: \
         'echo other' }}\n"
    )
}

/// A job that needs a stale job ran against the need's old commands: it's stale too, and its
/// pass doesn't let it skip once the workflow is regenerated.
#[test]
fn a_job_that_needs_a_stale_job_records_no_pass_either() {
    for mode in ["in_job", "planner"] {
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &needs_config(mode, "echo one"))
            .write("src/lib.rs", "pub fn one() {}\n")
            .generate();
        let mut sim = simulator(&repo);
        let mut step = |message: &str| {
            let sha = repo.commit(message);
            let report = sim.run(WORKFLOW, &push(&sha)).unwrap();
            let ran = [
                ran(&report, "build", "Run build"),
                ran(&report, "test", TEST_STEP),
                ran(&report, "other", OTHER_STEP),
            ];
            (ran, report)
        };
        let (ran, report) = step("initial");
        assert_eq!(ran, [true, true, true], "{mode}\n{report}");
        let (ran, report) = step("nothing changed");
        assert_eq!(ran, [false, false, false], "{mode}\n{report}");

        repo.write(".cigen/config.yml", &needs_config(mode, "echo two"));
        let (ran, report) = step("build changed, not regenerated");
        assert_eq!(
            ran,
            [true, true, false],
            "{mode}: build and test run\n{report}"
        );
        let said = logs(&report);
        assert!(
            said.contains("job `test`'s generated workflow"),
            "{mode}: {said}"
        );

        repo.generate();
        let (ran, report) = step("regenerated");
        assert_eq!(
            ran,
            [true, true, false],
            "{mode}: test last ran against the old build, so it runs again\n{report}"
        );
        let (ran, report) = step("regenerated again");
        assert_eq!(ran, [false, false, false], "{mode}\n{report}");
    }
}

/// The top level's `strict_inputs` decides, as a workflow's and a job's do, which steps a job's
/// hash sets aside: changed without regenerating, every job runs as it was generated.
#[test]
fn the_top_level_strict_inputs_changed_without_regenerating_runs_the_job() {
    let config = |strict: &str| {
        format!(
            "strict_inputs: {strict}\n{}",
            yaml_config("in_job", "echo one")
        )
    };
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("true"))
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let (test, _, report) = run(&repo, &mut sim, "initial");
    assert!(test, "{report}");
    let (test, _, report) = run(&repo, &mut sim, "nothing changed");
    assert!(!test, "{report}");

    repo.write(".cigen/config.yml", &config("false"));
    let (test, _, report) = run(&repo, &mut sim, "strict_inputs changed, not regenerated");
    assert!(test, "a stale workflow runs the job\n{report}");
    assert!(logs(&report).contains("run `cigen generate`"), "{report}");
}
