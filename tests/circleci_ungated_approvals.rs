//! An approval whose `triggers` limit it to some pipelines, in the config the setup job
//! continues with when it can't plan (`.circleci/ungated.yml`, #1072). That file leaves out the
//! limited jobs, and it used to leave out the approval too, with the `after:` edge to it, so on a
//! branch where the plan failed the job behind the approval ran with nobody approving it. The
//! fallback now holds every approval a job it runs waits for, on every pipeline, since without a
//! plan it can't tell which pipeline this is: a failed plan holds a job on `main` that `main`
//! wouldn't hold, and never releases one a branch would.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// `publish_bundle` waits for `approve_publish` on branches, and `announce` needs
/// `publish_bundle`, so it waits for the approval too.
const CONFIG: &str = "provider: circleci
workflows:
  ci:
    triggers: { pushes: ['**'] }
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Build, command: sh src/build.sh }
      approve_publish:
        circleci: { type: approval }
        triggers: { pushes: ['**', '!main'] }
      publish_bundle:
        image: cimg/base:current
        after: [approve_publish]
        steps:
          - run: { name: Publish, command: echo publish }
      announce:
        image: cimg/base:current
        needs: [publish_bundle]
        steps:
          - run: { name: Announce, command: echo announce }
";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/build.sh", "echo build\n")
        .generate();
    repo
}

/// A simulator in which `cigen plan` fails.
fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim.runner_env(
        "BASH_FUNC_cigen%%",
        "() { if [ \"$1\" = plan ]; then echo 'cigen plan broke' >&2; return 1; fi; command cigen \"$@\"; }",
    );
    sim
}

fn push(branch: &str, sha: &str) -> Event {
    Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    }
}

/// The workflow's jobs in `ungated.yml`, by name.
fn ungated_jobs(repo: &FixtureRepo) -> serde_yaml::Mapping {
    let text = std::fs::read_to_string(repo.path().join(".circleci/ungated.yml")).unwrap();
    let config: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let mut jobs = serde_yaml::Mapping::new();
    for workflow in config["workflows"].as_mapping().unwrap().values() {
        let Some(list) = workflow["jobs"].as_sequence() else {
            continue;
        };
        for entry in list {
            match entry {
                serde_yaml::Value::String(name) => {
                    jobs.insert(name.as_str().into(), serde_yaml::Value::Null);
                }
                serde_yaml::Value::Mapping(map) => {
                    for (name, body) in map {
                        jobs.insert(name.clone(), body.clone());
                    }
                }
                _ => {}
            }
        }
    }
    jobs
}

fn requires(jobs: &serde_yaml::Mapping, job: &str) -> Vec<String> {
    jobs.get(job)
        .unwrap_or_else(|| panic!("no job `{job}` in ungated.yml: {jobs:?}"))
        .get("requires")
        .and_then(serde_yaml::Value::as_sequence)
        .map(|list| {
            // `- name`, or `- name: terminal` as the gate requires them.
            list.iter()
                .filter_map(|item| match item {
                    serde_yaml::Value::Mapping(single) => single.keys().next()?.as_str(),
                    other => other.as_str(),
                })
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_fallback_holds_the_approval_and_every_edge_to_it() {
    let repo = fixture();
    let jobs = ungated_jobs(&repo);
    let approval = jobs
        .get("approve_publish")
        .unwrap_or_else(|| panic!("no approval in ungated.yml: {jobs:?}"));
    assert_eq!(approval["type"], "approval", "{jobs:?}");
    assert!(
        requires(&jobs, "publish_bundle").contains(&"approve_publish".to_string()),
        "{jobs:?}"
    );
    assert!(
        requires(&jobs, "announce").contains(&"publish_bundle".to_string()),
        "{jobs:?}"
    );
    let gate = requires(&jobs, "cigen_gate");
    for job in ["build", "publish_bundle", "announce"] {
        assert!(gate.contains(&job.to_string()), "{job}: {gate:?}");
    }
}

/// On a branch the plan failed on, the held approval holds `publish_bundle` and the job after
/// it, and the gate, which waits for them, doesn't pass. `build` still runs.
#[test]
fn a_failed_plan_on_a_branch_releases_nothing_behind_the_approval() {
    let repo = fixture();
    repo.commit("initial");
    repo.switch("feature", true);
    let sha = repo.commit("A change");
    let mut sim = simulator(&repo);
    sim.hold_approval("approve_publish");
    let report = sim.run_circleci(&push("feature", &sha)).unwrap();
    assert!(report.ran("build"), "{report}");
    for job in ["publish_bundle", "announce"] {
        assert!(!report.ran(job), "{job}\n{report}");
    }
    let gate_passed = (report.workflows.values())
        .flat_map(|run| run.jobs.values())
        .any(|job| job.id == "cigen_gate" && job.result == Outcome::Success);
    assert!(!gate_passed, "{report}");
}

/// Approved, the jobs behind it run.
#[test]
fn approved_the_jobs_behind_it_run() {
    let repo = fixture();
    repo.commit("initial");
    repo.switch("feature", true);
    let sha = repo.commit("A change");
    let mut sim = simulator(&repo);
    let report: PipelineReport = sim.run_circleci(&push("feature", &sha)).unwrap();
    for job in ["approve_publish", "build", "publish_bundle", "announce"] {
        assert!(report.ran(job), "{job}\n{report}");
    }
}

/// On `main`, which leaves the approval out when it plans, a failed plan holds the jobs anyway:
/// the fallback can't tell the pipelines apart, so it fails closed.
#[test]
fn a_failed_plan_on_main_holds_them_too() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    sim.hold_approval("approve_publish");
    let report = sim.run_circleci(&push("main", &sha)).unwrap();
    assert!(report.ran("build"), "{report}");
    assert!(!report.ran("publish_bundle"), "{report}");
}
