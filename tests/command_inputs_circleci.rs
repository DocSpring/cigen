//! Command inputs (#242) on CircleCI, end to end in mockci: the setup job runs each command when
//! it plans, hands each job what it printed (`CIGEN_COMMAND_OUTPUTS` in its `environment`), and
//! the job hashes that and gives it to its steps through `$BASH_ENV`, even when its own run would
//! print something else. A new output reruns the job; the same output skips it.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

fn fixture(job_value: &std::path::Path, seen: &std::path::Path) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                r#"image: cimg/base:current
env:
  VALUE_FILE: {job_value}
inputs:
  - src/**
  - command: cat "$VALUE_FILE"
    name: TOOL_VERSION
steps:
  - run:
      name: Run tests
      command: printf '%s' "${{TOOL_VERSION-unset}}" > {seen}
"#,
                job_value = job_value.display(),
                seen = seen.display()
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

fn run_green(sim: &mut Simulator, sha: &str) -> PipelineReport {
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

#[test]
fn the_job_hashes_and_uses_what_the_setup_job_ran() {
    let dir = tempfile::Builder::new()
        .prefix("cigen-command-inputs-")
        .tempdir_in("/tmp")
        .unwrap();
    let (plan_value, job_value, seen) = (
        dir.path().join("plan"),
        dir.path().join("job"),
        dir.path().join("seen"),
    );
    std::fs::write(&plan_value, "planned\n").unwrap();
    std::fs::write(&job_value, "the job's own run\n").unwrap();
    let repo = fixture(&job_value, &seen);
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("VALUE_FILE", &plan_value.display().to_string());
    let sha = repo.commit("initial");

    let report = run_green(&mut sim, &sha);
    assert!(report.ran("test"), "{report}");
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), "planned");
    let report = run_green(&mut sim, &sha);
    assert!(!report.ran("test"), "the same output: skip\n{report}");
    std::fs::write(&plan_value, "moved\n").unwrap();
    let report = run_green(&mut sim, &sha);
    assert!(
        report.ran("test"),
        "a new output: the job must run\n{report}"
    );
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), "moved");
}

/// An output holding a CircleCI pipeline value (`<< pipeline.id >>`) reaches the job as written:
/// the continuation config escapes it (`\<<`), so CircleCI neither fills it in nor refuses the
/// config.
#[test]
fn an_output_with_a_pipeline_value_reaches_the_job_as_written() {
    let dir = tempfile::Builder::new()
        .prefix("cigen-command-inputs-")
        .tempdir_in("/tmp")
        .unwrap();
    let (plan_value, job_value, seen) = (
        dir.path().join("plan"),
        dir.path().join("job"),
        dir.path().join("seen"),
    );
    std::fs::write(&plan_value, "<< pipeline.id >> and \\<< x\n").unwrap();
    std::fs::write(&job_value, "the job's own run\n").unwrap();
    let repo = fixture(&job_value, &seen);
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("VALUE_FILE", &plan_value.display().to_string());
    let sha = repo.commit("initial");
    let report = run_green(&mut sim, &sha);
    assert!(report.ran("test"), "{report}");
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        "<< pipeline.id >> and \\<< x"
    );
    let report = run_green(&mut sim, &sha);
    assert!(!report.ran("test"), "the same output: skip\n{report}");
}
