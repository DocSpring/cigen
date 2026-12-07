//! A job with a container `image:` and a `github: { container }` block runs in that image with
//! the block's other keys (`options`, `credentials`, …): they used to be dropped. Two different
//! images are a config error, and the container's keys are part of the job's hash.

use crate::support;

use serde_json::Value as Json;
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

fn repo(container: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: golang:1.24\n        \
             inputs: ['src/**']\n        github:\n          container:\n{container}        \
             steps:\n          - run: go test ./...\n"
        ),
    )
    .write("src/main.go", "package main\n");
    repo
}

const OPTIONS: &str = "            image: golang:1.24\n            options: --security-opt seccomp=unconfined\n            \
    credentials:\n              username: ${{ github.actor }}\n              password: ${{ secrets.REGISTRY_TOKEN }}\n";

#[test]
fn the_containers_other_keys_are_kept() {
    let repo = repo(OPTIONS);
    repo.generate();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let container = &workflow["jobs"]["test"]["container"];
    assert_eq!(container["image"], Value::from("golang:1.24"), "{text}");
    assert_eq!(
        container["options"],
        Value::from("--security-opt seccomp=unconfined"),
        "{text}"
    );
    assert_eq!(
        container["credentials"]["password"],
        Value::from("${{ secrets.REGISTRY_TOKEN }}"),
        "{text}"
    );
    assert_eq!(
        workflow["jobs"]["test"]["runs-on"],
        Value::from("ubuntu-latest")
    );
}

#[test]
fn without_an_image_of_its_own_the_container_takes_the_jobs() {
    let repo = repo("            options: --cpus 2\n");
    repo.generate();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let container = &workflow["jobs"]["test"]["container"];
    assert_eq!(container["image"], Value::from("golang:1.24"), "{text}");
    assert_eq!(container["options"], Value::from("--cpus 2"), "{text}");
}

/// A `runs-on` of the job's own picks the runner and nothing else: the job still runs in its
/// `image:`, which its hash covers, with the container's other keys.
#[test]
fn with_its_own_runs_on_the_job_still_runs_in_its_image() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: golang:1.24\n        \
         inputs: ['src/**']\n        github:\n          runs-on: self-hosted\n          container:\n            \
         options: --cpus 2\n        steps:\n          - run: go test ./...\n      \
         plain:\n        image: golang:1.24\n        inputs: ['src/**']\n        github:\n          \
         runs-on: [self-hosted, linux]\n        steps:\n          - run: go vet ./...\n",
    )
    .write("src/main.go", "package main\n")
    .generate();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let test = &workflow["jobs"]["test"];
    assert_eq!(test["runs-on"], Value::from("self-hosted"), "{text}");
    assert_eq!(
        test["container"]["image"],
        Value::from("golang:1.24"),
        "{text}"
    );
    assert_eq!(
        test["container"]["options"],
        Value::from("--cpus 2"),
        "{text}"
    );
    let plain = &workflow["jobs"]["plain"];
    assert_eq!(
        plain["container"]["image"],
        Value::from("golang:1.24"),
        "{text}"
    );
}

#[test]
fn two_different_images_are_an_error() {
    let repo = repo("            image: golang:1.23\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], false, "{report}");
    let message = report["errors"][0]["message"].as_str().unwrap();
    assert!(
        message.contains("`image: golang:1.24`") && message.contains("golang:1.23"),
        "{report}"
    );
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .env_remove("GITHUB_OUTPUT")
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn the_containers_options_and_credentials_are_in_the_jobs_hash() {
    let base = hash(&repo(OPTIONS));
    let options = hash(&repo(
        &OPTIONS.replace("seccomp=unconfined", "seccomp=default"),
    ));
    let credentials = hash(&repo(&OPTIONS.replace("REGISTRY_TOKEN", "OTHER_TOKEN")));
    assert_ne!(base, options);
    assert_ne!(base, credentials);
    assert_ne!(options, credentials);
}

/// The merged container's image is the job's `image:`, so its digest is in the hash like any
/// other image (`tests/it/image_digests.rs`): a new image behind the tag reruns the job.
#[test]
fn a_tag_behind_a_merged_container_reruns_the_job_when_it_moves() {
    use support::registry::{FakeRegistry, digest};
    use support::skip::{WORKFLOW, push, simulator, tests_ran};

    let registry = FakeRegistry::start(&digest('a'));
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: {}/app:latest\ninputs: \"src/**\"\ngithub:\n  container:\n    options: --cpus 2\n\
                 steps:\n  - run:\n      name: Run tests\n      command: echo tested\n",
                registry.host
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    sim.runner_env("CIGEN_IMAGE_DIGESTS", "");
    let sha = repo.commit("initial");

    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    registry.set_digest(&digest('b'));
    let moved = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&moved),
        "a new image behind the tag must rerun the job\n{moved}"
    );
}
