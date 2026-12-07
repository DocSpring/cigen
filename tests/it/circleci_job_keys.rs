//! A job's `circleci:` block reaches the generated config. Its job keys (`working_directory`,
//! `shell`, `machine`, ...) go into the job, `environment` merges with the job's `env:`, and the
//! keys CircleCI reads on a workflow's job entry (`context`, `serial-group`) go there. A key that
//! clashes with one cigen writes is an error that says what to write instead.

use crate::support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

const JOB: &str = "        image: cimg/base:current\n        inputs: ['src/**']\n";

/// A config with one job, `build`, whose job-level YAML (indented under it) is `job`.
fn config(job: &str) -> String {
    format!(
        "provider: circleci\ncircleci:\n  parameters:\n    dir:\n      type: string\n      default: app\nworkflows:\n  ci:\n    jobs:\n      build:\n{job}        steps:\n          - run: test \"$FROM_BLOCK\" = block && test \"$FROM_ENV\" = env\n"
    )
}

fn generate(job: &str) -> (FixtureRepo, std::process::Output) {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(job))
        .write("src/app.sh", "echo app\n");
    let output = support::cigen()
        .args(["generate"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    (repo, output)
}

fn main_yml(repo: &FixtureRepo) -> serde_yaml::Value {
    serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap())
        .unwrap()
}

#[test]
fn job_keys_pass_through_and_environment_merges_with_env() {
    let block = "        env:\n          FROM_ENV: env\n        circleci:\n          working_directory: ~/project\n          environment:\n            FROM_BLOCK: block\n";
    let (repo, output) = generate(&format!("{JOB}{block}"));
    assert!(output.status.success(), "{output:?}");
    let main = main_yml(&repo);
    let job = &main["jobs"]["build"];
    assert_eq!(job["working_directory"], "~/project", "{job:?}");
    assert_eq!(job["environment"]["FROM_BLOCK"], "block", "{job:?}");
    assert_eq!(job["environment"]["FROM_ENV"], "env", "{job:?}");

    // Keys mockci doesn't model reach the config too.
    let more = "        circleci:\n          shell: /bin/bash -eo pipefail\n          circleci_ip_ranges: true\n";
    let (other, output) = generate(&format!("{JOB}{more}"));
    assert!(output.status.success(), "{output:?}");
    let other = main_yml(&other);
    assert_eq!(other["jobs"]["build"]["shell"], "/bin/bash -eo pipefail");
    assert_eq!(other["jobs"]["build"]["circleci_ip_ranges"], true);

    // And the job really runs with both variables.
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let event = Event::Push {
        branch: "main".into(),
        sha,
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("build").result, Outcome::Success, "{report}");
}

#[test]
fn workflow_entry_keys_go_on_the_workflow_entry() {
    let block = "        circleci:\n          context: [deploy-secrets]\n          serial-group: << pipeline.project.slug >>/deploy\n";
    let (repo, output) = generate(&format!("{JOB}{block}"));
    assert!(output.status.success(), "{output:?}");
    let main = main_yml(&repo);
    let entries = serde_yaml::to_string(&main["workflows"]["ci"]["jobs"]).unwrap();
    assert!(entries.contains("deploy-secrets"), "{entries}");
    assert!(entries.contains("serial-group"), "{entries}");
    assert!(main["jobs"]["build"].get("context").is_none());
}

#[test]
fn a_pipeline_value_in_a_block_key_goes_into_the_hash() {
    for block in [
        "        circleci:\n          working_directory: ~/<< pipeline.parameters.dir >>\n",
        "        circleci:\n          context: << pipeline.parameters.dir >>\n",
    ] {
        let (repo, output) = generate(&format!("{JOB}{block}"));
        assert!(output.status.success(), "{output:?}");
        let job = serde_yaml::to_string(&main_yml(&repo)["jobs"]["build"]).unwrap();
        assert!(job.contains("cigen hash"), "{block}: {job}");
        assert!(
            job.contains("--uses-pipeline-value 'build=pipeline.parameters.dir'"),
            "{block}: {job}"
        );
    }
    let (repo, output) = generate(JOB);
    assert!(output.status.success(), "{output:?}");
    let job = serde_yaml::to_string(&main_yml(&repo)["jobs"]["build"]).unwrap();
    assert!(job.contains("cigen hash"), "{job}");
}

#[test]
fn keys_that_clash_with_what_cigen_writes_are_errors() {
    for (block, says) in [
        (
            "        env:\n          FROM_ENV: env\n        circleci:\n          environment:\n            FROM_ENV: block\n",
            "`FROM_ENV` is set in both",
        ),
        (
            "        circleci:\n          docker:\n            - image: cimg/node:current\n",
            "`docker`",
        ),
        (
            "        circleci:\n          machine:\n            image: ubuntu-2404:current\n",
            "`machine`",
        ),
        (
            "        circleci:\n          steps:\n            - run: echo hi\n",
            "`steps`",
        ),
        ("        circleci:\n          requires: [lint]\n", "`needs`"),
        (
            "        circleci:\n          filters:\n            branches:\n              only: main\n",
            "`filters`",
        ),
    ] {
        let (_repo, output) = generate(&format!("{JOB}{block}"));
        assert!(!output.status.success(), "{block}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(says), "{block}: {stderr}");
        assert!(stderr.contains("`build`"), "{block}: {stderr}");
    }
}

#[test]
fn a_job_without_an_image_can_set_its_own_executor() {
    let block = "        circleci:\n          machine:\n            image: ubuntu-2404:current\n";
    let job = "        inputs: ['src/**']\n".to_string() + block;
    let (repo, output) = generate(&job);
    assert!(output.status.success(), "{output:?}");
    let main = main_yml(&repo);
    assert_eq!(
        main["jobs"]["build"]["machine"]["image"],
        "ubuntu-2404:current"
    );
    assert!(main["jobs"]["build"].get("docker").is_none());
}

/// A job with no `image` gets the core's default, `ubuntu-latest`: a GitHub runner label, not
/// a Docker image. On CircleCI it runs on the image the setup job uses, a pinned `cimg/base`.
#[test]
fn a_job_without_an_image_runs_on_the_setup_jobs_image() {
    let (repo, output) = generate("        inputs: ['src/**']\n");
    assert!(output.status.success(), "{output:?}");
    let setup: serde_yaml::Value = serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap(),
    )
    .unwrap();
    let setup_image = setup["jobs"]["setup"]["docker"][0]["image"]
        .as_str()
        .unwrap();
    assert!(setup_image.starts_with("cimg/base:"), "{setup_image}");
    let main = main_yml(&repo);
    assert_eq!(main["jobs"]["build"]["docker"][0]["image"], setup_image);
}

/// cigen needs a job's container count to record its pass (through its recorder) and to check
/// every container in `cigen_gate`. A value it can't read as a whole number would pass as one
/// container: each container would record its own pass, and the gate would count one marker.
#[test]
fn parallelism_must_be_a_whole_number() {
    for value in [
        "<< parameters.n >>",
        "<< pipeline.parameters.n >>",
        "'2'",
        "0",
        "2.5",
    ] {
        let block = format!("        circleci:\n          parallelism: {value}\n");
        let (_repo, output) = generate(&format!("{JOB}{block}"));
        assert!(!output.status.success(), "{value}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("`parallelism`"), "{value}: {stderr}");
        assert!(stderr.contains("`build`"), "{value}: {stderr}");
    }
    let (repo, output) = generate(&format!(
        "{JOB}        circleci:\n          parallelism: 3\n"
    ));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(main_yml(&repo)["jobs"]["build"]["parallelism"], 3);
}
