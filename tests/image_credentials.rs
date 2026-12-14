//! A job's own image in a private registry: `image: { name: <image>, credentials }`, or
//! `image: { built_by: <job>, credentials }` for one built in the workflow. CircleCI gets the login
//! as the image's `auth`, GitHub Actions as the container's `credentials`. The password names a
//! secret, never holds one, and the login stays out of the job's hash.

mod support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const CIRCLECI_LOGIN: &str = "{ username: acme-bot, password: $REGISTRY_PASSWORD }";
const GITHUB_LOGIN: &str =
    "{ username: '${{ github.actor }}', password: '${{ secrets.GITHUB_TOKEN }}' }";

fn job(image: &str) -> String {
    format!(
        "image: {image}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo tests\n"
    )
}

fn fixture(provider: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(".cigen/workflows/ci/jobs/test.yml", &job(image))
        .write("src/index.js", "export const one = 1;\n");
    repo
}

fn read(repo: &FixtureRepo, path: &str) -> serde_yaml::Value {
    serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(path)).unwrap()).unwrap()
}

fn circleci_image(repo: &FixtureRepo, job: &str) -> serde_yaml::Value {
    read(repo, ".circleci/main.yml")["jobs"][job]["docker"][0].clone()
}

#[test]
fn circleci_signs_in_to_pull_a_jobs_own_image() {
    let repo = fixture(
        "circleci",
        &format!("{{ name: ghcr.io/acme/ci:1, credentials: {CIRCLECI_LOGIN} }}"),
    );
    repo.generate();
    let image = circleci_image(&repo, "test");
    assert_eq!(image["image"], "ghcr.io/acme/ci:1");
    assert_eq!(image["auth"]["username"], "acme-bot");
    assert_eq!(image["auth"]["password"], "$REGISTRY_PASSWORD");
}

/// A plain image name, or a mapping without `credentials`, has no `auth`.
#[test]
fn an_image_without_credentials_has_no_auth() {
    for image in ["ghcr.io/acme/ci:1", "{ name: ghcr.io/acme/ci:1 }"] {
        let repo = fixture("circleci", image);
        repo.generate();
        let generated = circleci_image(&repo, "test");
        assert_eq!(generated["image"], "ghcr.io/acme/ci:1", "{image}");
        assert!(generated.get("auth").is_none(), "{image}: {generated:?}");
    }
}

/// The login on an image the workflow builds stays when the setup job fills its tag in.
#[test]
fn circleci_signs_in_to_pull_an_image_built_in_the_workflow() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci
workflows:
  ci:
    jobs:
      build_ci:
        image: cimg/base:current
        inputs: ['docker/ci/**']
        image_output: {{ name: ghcr.io/acme/ci, tag: 'ci-{{hash}}' }}
        steps:
          - run: echo \"pushing $CIGEN_IMAGE\"
      test:
        image: {{ built_by: build_ci, credentials: {CIRCLECI_LOGIN} }}
        inputs: ['src/**']
        steps:
          - run: echo testing
"
        ),
    )
    .write("docker/ci/Dockerfile", "FROM debian\n")
    .write("src/app.txt", "one\n")
    .generate();
    let image = circleci_image(&repo, "test");
    assert_eq!(image["auth"]["username"], "acme-bot");
    assert_eq!(image["auth"]["password"], "$REGISTRY_PASSWORD");

    let digests = repo.path().join(".git/image-digests.json");
    std::fs::write(
        &digests,
        format!("{{\"cimg/base:current\": \"sha256:{}\"}}", "0".repeat(64)),
    )
    .unwrap();
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env(
        "CIGEN_IMAGE_DIGESTS",
        &format!("file://{}", digests.display()),
    );
    let sha = repo.commit("initial");
    let report = sim
        .run_circleci(&Event::Push {
            branch: "main".into(),
            sha,
        })
        .expect("run the pipeline");
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");
    let pulled = report
        .job("test")
        .image
        .clone()
        .expect("the test job's image");
    assert!(pulled.starts_with("ghcr.io/acme/ci:ci-"), "{pulled}");
}

#[test]
fn github_gives_the_container_its_credentials() {
    let repo = fixture(
        "github",
        &format!("{{ name: 'ghcr.io/acme/ci:1', credentials: {GITHUB_LOGIN} }}"),
    );
    repo.generate();
    let container = &read(&repo, WORKFLOW)["jobs"]["test"]["container"];
    assert_eq!(container["image"], "ghcr.io/acme/ci:1");
    assert_eq!(container["credentials"]["username"], "${{ github.actor }}");
    assert_eq!(
        container["credentials"]["password"],
        "${{ secrets.GITHUB_TOKEN }}"
    );
}

#[test]
fn the_image_mapping_and_its_password_are_checked() {
    for (provider, image, expected) in [
        (
            "circleci",
            "{ name: ghcr.io/acme/ci:1, credentials: { username: bot, password: hunter2 } }",
            "`password` must be an environment variable, such as `$REGISTRY_PASSWORD`",
        ),
        (
            "github",
            "{ name: 'ghcr.io/acme/ci:1', credentials: { username: bot, password: hunter2 } }",
            "`password` must be a `${{ }}` expression",
        ),
        (
            "circleci",
            "{ name: ghcr.io/acme/ci:1, credentials: { username: bot } }",
            "`credentials` needs a `username` and a `password`",
        ),
        (
            "circleci",
            "{ name: ghcr.io/acme/ci:1, credentials: { username: bot, password: $P, token: x } }",
            "unknown setting `token`",
        ),
        (
            "circleci",
            "{ name: ghcr.io/acme/ci:1, built_by: build }",
            "`image` takes `name` or `built_by`, not both",
        ),
        (
            "circleci",
            "{ credentials: { username: bot, password: $P } }",
            "`image` as a mapping needs `name` (the image) or `built_by`",
        ),
        (
            "circleci",
            "{ name: ghcr.io/acme/ci:1, pull: always }",
            "takes `name` or `built_by`, and `credentials`, not `pull`",
        ),
        (
            "github",
            &format!("{{ name: ubuntu-latest, credentials: {GITHUB_LOGIN} }}"),
            "`ubuntu-latest` is a runner, not a container image",
        ),
    ] {
        let repo = fixture(provider, image);
        let error = repo.try_generate().expect_err(image);
        assert!(
            error.contains(expected) && error.contains("jobs.test.image"),
            "{provider} {image}: {error}"
        );
    }
}

#[test]
fn github_refuses_credentials_given_twice() {
    let repo = fixture(
        "github",
        &format!("{{ name: 'ghcr.io/acme/ci:1', credentials: {GITHUB_LOGIN} }}"),
    );
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "{}github:\n  container:\n    credentials: {GITHUB_LOGIN}\n",
            job(&format!(
                "{{ name: 'ghcr.io/acme/ci:1', credentials: {GITHUB_LOGIN} }}"
            ))
        ),
    );
    let error = repo.try_generate().expect_err("credentials in both places");
    assert!(
        error.contains("has `credentials` in `image` and in `github: { container }`"),
        "{error}"
    );
}

/// Adding a login, or rotating one, reruns nothing: the job runs what it ran before.
#[test]
fn changing_only_the_credentials_doesnt_rerun_the_job() {
    let image =
        "ghcr.io/acme/ci:1@sha256:1111111111111111111111111111111111111111111111111111111111111111";
    let repo = fixture("github", &format!("'{image}'"));
    repo.generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    for credentials in [
        GITHUB_LOGIN,
        "{ username: '${{ secrets.REGISTRY_USER }}', password: '${{ secrets.REGISTRY_PASSWORD }}' }",
    ] {
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job(&format!(
                "{{ name: '{image}', credentials: {credentials} }}"
            )),
        );
        repo.generate();
        let sha = repo.commit("other credentials");
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            !tests_ran(&run),
            "credentials {credentials} reran the job\n{run}"
        );
    }
}

/// On CircleCI the generated config holds everything the job's hash reads, its definition digest
/// included: with the login added, it differs only by the image's `auth`.
#[test]
fn circleci_credentials_change_only_the_images_auth() {
    let generated = |image: &str| {
        let repo = fixture("circleci", image);
        repo.generate();
        let mut config = read(&repo, ".circleci/main.yml");
        let docker = config["jobs"]["test"]["docker"][0]
            .as_mapping_mut()
            .expect("the job's image");
        docker.remove("auth");
        config
    };
    assert_eq!(
        generated("ghcr.io/acme/ci:1"),
        generated(&format!(
            "{{ name: ghcr.io/acme/ci:1, credentials: {CIRCLECI_LOGIN} }}"
        )),
    );
}

/// The config names the secret; its value, set in the environment `cigen generate` runs in, never
/// reaches a generated file.
#[test]
fn a_secrets_value_never_reaches_the_generated_files() {
    const SECRET: &str = "s3cr3t-registry-token-value";
    for (provider, login, dir) in [
        ("circleci", CIRCLECI_LOGIN, ".circleci"),
        ("github", GITHUB_LOGIN, ".github"),
    ] {
        let repo = fixture(
            provider,
            &format!("{{ name: 'ghcr.io/acme/ci:1', credentials: {login} }}"),
        );
        let status = support::cigen_std()
            .arg("generate")
            .current_dir(repo.path())
            .env("REGISTRY_PASSWORD", SECRET)
            .env("GITHUB_TOKEN", SECRET)
            .status()
            .unwrap();
        assert!(status.success(), "{provider}");
        let mut files = vec![repo.path().join(dir)];
        let mut read_any = false;
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(
                    std::fs::read_dir(&path)
                        .unwrap()
                        .map(|entry| entry.unwrap().path()),
                );
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                read_any = true;
                assert!(!text.contains(SECRET), "{provider}: {}", path.display());
            }
        }
        assert!(read_any, "{provider}: nothing was generated");
    }
}
