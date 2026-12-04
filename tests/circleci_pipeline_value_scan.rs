//! Which CircleCI jobs the pipeline-value scanner plans, from the generated config: a value in
//! an image or a service's image goes into the hash step; `pipeline.number`, an orb step and a
//! job that needs one get no hash step; a pinned orb listed in `orbs_without_pipeline_values`
//! is planned, and moving its pin changes the job's hash; an unpinned one is a generate error.

mod support;

use support::fixture_repo::FixtureRepo;

/// The jobs as written to `.circleci/main.yml`, as YAML text.
fn main_job(repo: &FixtureRepo, job: &str) -> String {
    let main: serde_yaml::Value = serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap(),
    )
    .unwrap();
    serde_yaml::to_string(&main["jobs"][job]).unwrap()
}

/// A value in an image or a service's image is planned, with the value in the hash step.
#[test]
fn a_job_whose_images_use_a_pipeline_value_hashes_it() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  parameters:\n    tag:\n      type: string\n      default: current\nservices:\n  db:\n    image: \"postgres:<< pipeline.parameters.tag >>\"\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/image.yml",
        "image: \"cimg/base:<< pipeline.parameters.tag >>\"\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo image\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/service.yml",
        "image: cimg/base:current\nservices: [db]\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo service\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    for job in ["image", "service"] {
        let definition = main_job(&repo, job);
        assert!(
            definition.contains("--uses-pipeline-value")
                && definition.contains("pipeline.parameters.tag"),
            "{job}: {definition}"
        );
    }
}

/// What the scanner can't vouch for keeps the job always running (no hash step), and every
/// job that needs it.
#[test]
fn per_pipeline_values_unreadable_tags_and_orb_steps_always_run() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@5.2.0\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/number.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo << pipeline.number >>\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/orb.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/after.yml",
        "image: cimg/base:current\nneeds: orb\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo after\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/plain.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo plain\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    for job in ["number", "orb", "after"] {
        let definition = main_job(&repo, job);
        assert!(!definition.contains("cigen hash"), "{job}: {definition}");
    }
    assert!(main_job(&repo, "plain").contains("cigen hash"));
}

#[test]
fn a_pinned_orb_listed_as_reading_no_pipeline_values_is_planned() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@5.2.0\n  orbs_without_pipeline_values: [node]\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/orb.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    assert!(main_job(&repo, "orb").contains("cigen hash"));
}

#[test]
fn moving_a_listed_orbs_pin_changes_the_jobs_hash() {
    let hash = |pin: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!("provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@{pin}\n  orbs_without_pipeline_values: [node]\n"),
        )
        .write(
            ".cigen/workflows/ci/jobs/orb.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
        )
        .write("src/app.sh", "echo app\n");
        repo.commit("initial");
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "orb"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_ne!(hash("5.2.0"), hash("5.3.0"));
}

#[test]
fn a_listed_orb_must_be_pinned_to_an_exact_version() {
    for orbs in [
        "  orbs:\n    node: circleci/node@5\n",
        "  orbs:\n    node: circleci/node@volatile\n",
        "",
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: circleci\ncircleci:\n{orbs}  orbs_without_pipeline_values: [node]\n"
            ),
        )
        .write(
            ".cigen/workflows/ci/jobs/orb.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
        );
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["generate", "--config", ".cigen"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{orbs}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("orbs_without_pipeline_values") && stderr.contains("node"),
            "{stderr}"
        );
    }
}
