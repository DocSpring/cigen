//! Tag pipelines on CircleCI (`triggers: tags`, #36), in mockci. CircleCI runs no job for a tag
//! without a tag filter, and needs one on every job a tagged job requires, so cigen gives one to
//! every job of a workflow with `tags` (the recorder and the gate included) and to the setup
//! job. A tag pipeline never skips and never records: a branch's pass says nothing about a tag,
//! and a tag's empty branch would put its record where the next tag looks first.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
workflows:
  ci:
    triggers:
      pushes: [main, 'feature/**']
      tags: ['v**', '!v0*']
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: sh src/build.sh }
      test:
        image: cimg/base:current
        needs: build
        inputs: ['tests/**']
        circleci: { parallelism: 2 }
        steps:
          - run: { name: Test, command: sh tests/test.sh }
  other:
    jobs:
      lint:
        image: cimg/base:current
        inputs: ['lint/**']
        steps:
          - run: { name: Lint, command: echo linting }
";

fn fixture() -> (FixtureRepo, Simulator, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write(
            "src/build.sh",
            "echo \"building ${CIRCLE_TAG:-a branch}\"\n",
        )
        .write("tests/test.sh", "echo testing\n")
        .write("lint/rules", "x\n")
        .generate();
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    (repo, sim, sha)
}

fn tag(sim: &mut Simulator, name: &str, sha: &str) -> PipelineReport {
    let event = Event::TagPush {
        tag: name.into(),
        sha: sha.into(),
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

fn push(sim: &mut Simulator, branch: &str, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

/// The jobs of `workflow` that ran, by name, sorted.
fn ran(report: &PipelineReport, workflow: &str) -> Vec<String> {
    let mut jobs: Vec<String> = report
        .workflows
        .get(workflow)
        .map(|run| {
            run.jobs
                .values()
                .filter(|job| job.result != Outcome::Skipped)
                .map(|job| job.id.clone())
                .collect()
        })
        .unwrap_or_default();
    jobs.sort();
    jobs
}

const EVERY_JOB: [&str; 4] = ["build", "cigen_gate_ci", "cigen_record_test", "test"];

#[test]
fn a_tag_pipeline_runs_every_job_its_workflow_takes_and_nothing_else() {
    let (_repo, mut sim, sha) = fixture();
    let report = tag(&mut sim, "v1.2.3+build/x", &sha);
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(ran(&report, "ci"), EVERY_JOB, "{report}");
    assert_eq!(report.job("cigen_gate_ci").result, Outcome::Success);
    assert!(
        report
            .job("build")
            .step("Build")
            .log
            .contains("building v1.2.3+build/x"),
        "{report}"
    );
    // `other` has no `tags`, so its jobs have no tag filter and none runs.
    assert!(ran(&report, "other").is_empty(), "{report}");
}

/// `v**` takes `v0.9`, then `!v0*` takes it away: the last pattern that matches decides. A
/// pattern reads a tag as GitHub does, so `*` stops at a `/` where `**` doesn't.
#[test]
fn a_tag_the_patterns_leave_out_runs_nothing() {
    let (repo, mut sim, sha) = fixture();
    for name in ["v0.9", "nightly"] {
        let report = tag(&mut sim, name, &sha);
        assert!(!report.workflows.contains_key("ci"), "{name}: {report}");
        assert!(ran(&report, "other").is_empty(), "{name}: {report}");
    }
    repo.write(".cigen/config.yml", &CONFIG.replace("'v**'", "'v*'"));
    repo.generate();
    let sha = repo.commit("tags: v*");
    let report = tag(&mut sim, "v1.2.3+build/x", &sha);
    assert!(!report.workflows.contains_key("ci"), "{report}");
    assert!(ran(&report, "other").is_empty(), "{report}");
}

#[test]
fn a_tag_pipeline_never_skips_on_a_branch_pass_and_never_records() {
    let (_repo, mut sim, sha) = fixture();
    let report = push(&mut sim, "main", &sha);
    assert!(report.ran("build"), "{report}");
    // A branch reuses `main`'s passes.
    let report = push(&mut sim, "feature/x", &sha);
    assert!(!report.ran("build"), "{report}");
    // Two tags on the same commit: the first records nothing the second could reuse.
    for name in ["v1.0.0", "v1.0.1"] {
        let report = tag(&mut sim, name, &sha);
        assert_eq!(ran(&report, "ci"), EVERY_JOB, "{name}: {report}");
        let plan = &report.job("setup").step("Plan jobs").log;
        assert!(plan.contains("A tag pipeline, so every job runs"), "{plan}");
        for (job, step) in [("build", "Mark pass"), ("cigen_record_test", "Mark pass")] {
            let log = &report.job(job).step(step).log;
            assert!(
                log.contains("A tag pipeline records no pass."),
                "{job}: {log}"
            );
        }
        assert!(
            report
                .setup
                .iter()
                .chain(report.workflows.values())
                .flat_map(|run| run.jobs.values())
                .flat_map(|job| &job.cache_events)
                .all(|event| event.action != "save"),
            "{name}: {report}"
        );
    }
    // A branch is unchanged: it still reuses its passes.
    let report = push(&mut sim, "main", &sha);
    assert!(!report.ran("build"), "{report}");
}

/// A green tag, then another tag on a commit where `build`'s input changed: `build` runs.
#[test]
fn a_changed_input_runs_the_job_on_the_next_tag() {
    let (repo, mut sim, sha) = fixture();
    let report = tag(&mut sim, "v1.0.0", &sha);
    assert_eq!(report.conclusion(), Outcome::Success, "{report}");
    repo.write("src/build.sh", "echo building again\n");
    let changed = repo.commit("change build");
    let report = tag(&mut sim, "v1.0.1", &changed);
    assert!(
        report
            .job("build")
            .step("Build")
            .log
            .contains("building again"),
        "{report}"
    );
}

/// Every job of a workflow with `tags`, and the setup job, has the tag filter, so none is left
/// out on a tag (mockci refuses a tagged job that requires one without).
#[test]
fn every_job_of_a_tagged_workflow_and_the_setup_job_have_the_tag_filter() {
    let config = CONFIG.replace(
        "      test:\n",
        "      hold:\n        needs: build\n        circleci: { type: approval }\n      test:\n",
    )
    .replace("        needs: build\n        inputs: ['tests/**']", "        needs: hold\n        inputs: ['tests/**']");
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config)
        .write("src/build.sh", "echo building\n")
        .write("tests/test.sh", "echo testing\n")
        .generate();
    let read = |file: &str| -> Value {
        let text = std::fs::read_to_string(repo.path().join(".circleci").join(file)).unwrap();
        serde_yaml::from_str(&text).unwrap()
    };
    let filter: Value = serde_yaml::from_str("tags: { only: /.*/ }").unwrap();
    let entries = |config: &Value, workflow: &str| -> Vec<(String, Option<Value>)> {
        config["workflows"][workflow]["jobs"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|entry| match entry {
                Value::String(name) => (name.clone(), None),
                Value::Mapping(single) => {
                    let (name, settings) = single.iter().next().unwrap();
                    (
                        name.as_str().unwrap().to_string(),
                        settings.get("filters").cloned(),
                    )
                }
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let main = read("main.yml");
    let ci = entries(&main, "ci");
    let names: Vec<&str> = ci.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "build",
            "hold",
            "test",
            "cigen_record_test",
            "cigen_gate_ci"
        ]
    );
    for (name, filters) in &ci {
        assert_eq!(filters.as_ref(), Some(&filter), "{name}");
    }
    for (name, filters) in entries(&main, "other") {
        assert_eq!(filters, None, "{name}");
    }
    assert_eq!(
        entries(&read("config.yml"), "setup"),
        [("setup".to_string(), Some(filter))]
    );
}
