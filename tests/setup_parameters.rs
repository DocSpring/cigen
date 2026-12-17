//! cigen's own pipeline parameters in the continued config (#879): `skip_cache` and the
//! placements' force parameter are declared in `main.yml` too, so a job there reads the value the
//! pipeline was started with, or the default. A project parameter of the same name is refused.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

/// `test` has a `home` form, which the command places. `report` echoes both parameters.
const CONFIG: &str = "provider: circleci
placements:
  command: ./place-jobs
  force_default: force_default_form
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Test, command: echo test on cloud }
        placements:
          home:
            steps:
              - run: { name: Test, command: echo test at home }
      report:
        image: cimg/base:current
        steps:
          - run:
              name: Report
              command: 'echo \"skip_cache=<< pipeline.parameters.skip_cache >> force=<< pipeline.parameters.force_default_form >>\"'
";

fn fixture(config: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/main.txt", "main\n")
        .write("place-jobs", "#!/bin/sh\necho test=home\n");
    {
        use std::os::unix::fs::PermissionsExt;
        let path = repo.path().join("place-jobs");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    repo.generate();
    let sha = repo.commit("initial");
    (repo, sha)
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

/// `report`'s log in a pipeline started with `parameters`.
fn report(parameters: &[(&str, bool)]) -> String {
    let (repo, sha) = fixture(CONFIG);
    let mut sim = simulator(&repo);
    let parameters = (parameters.iter())
        .map(|(name, value)| (name.to_string(), (*value).into()))
        .collect();
    let report = sim
        .run_circleci_with(
            &Event::Push {
                branch: "main".into(),
                sha,
            },
            parameters,
        )
        .expect("run the pipeline");
    assert_eq!(report.job("report").result, Outcome::Success, "{report}");
    (report.job("report").steps.iter())
        .map(|step| step.log.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_job_reads_the_setup_parameters_the_pipeline_was_started_with() {
    let log = report(&[("skip_cache", true), ("force_default_form", true)]);
    assert!(log.contains("skip_cache=true force=true"), "{log}");
}

#[test]
fn a_job_reads_their_defaults_when_unset() {
    let log = report(&[]);
    assert!(log.contains("skip_cache=false force=false"), "{log}");
}

#[test]
fn the_continued_config_declares_them() {
    let (repo, _) = fixture(CONFIG);
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let main: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    for name in ["skip_cache", "force_default_form"] {
        assert_eq!(main["parameters"][name]["type"], "boolean", "{text}");
        assert_eq!(main["parameters"][name]["default"], false, "{text}");
    }
}

#[test]
fn a_project_parameter_of_the_same_name_is_refused() {
    for (name, why) in [
        ("skip_cache", "cigen declares it"),
        (
            "force_default_form",
            "`placements: { force_default: force_default_form }` declares it",
        ),
    ] {
        let config = CONFIG.replacen(
            "provider: circleci\n",
            &format!("provider: circleci\ncircleci:\n  parameters:\n    {name}: {{ type: boolean, default: false }}\n"),
            1,
        );
        let repo = FixtureRepo::new();
        repo.write(".cigen/config.yml", &config);
        let error = repo.try_generate().unwrap_err();
        assert!(
            error.contains(&format!("declares the pipeline parameter `{name}`"))
                && error.contains(why),
            "{name}: {error}"
        );
    }
}
