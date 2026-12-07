//! Issue #241: a service image in a private registry needs registry credentials. The services
//! module passes `credentials: { username, password }` to GitHub's `services.<id>.credentials`
//! and to CircleCI's `auth` on the service's image. Credentials never enter the job's hash, and a
//! password must be a reference to a secret, never the secret itself.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const GITHUB_CREDENTIALS: &str =
    "{ username: '${{ github.actor }}', password: '${{ secrets.GITHUB_TOKEN }}' }";

fn job(services: &str, image: &str) -> String {
    format!(
        "{image}modules:\n  - services: {services}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo \"url=$DATABASE_URL\"\n"
    )
}

fn fixture(provider: &str, services: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(".cigen/workflows/ci/jobs/test.yml", &job(services, image))
        .write("src/index.js", "export const one = 1;\n");
    repo
}

fn read(repo: &FixtureRepo, path: &str) -> serde_yaml::Value {
    serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(path)).unwrap()).unwrap()
}

#[test]
fn github_gets_the_services_credentials() {
    let services = format!(
        "{{ postgres: {{ image: 'ghcr.io/acme/postgres:17', credentials: {GITHUB_CREDENTIALS} }} }}"
    );
    let repo = fixture("github", &services, "");
    repo.generate();
    let workflow = read(&repo, ".github/workflows/ci.yml");
    let service = &workflow["jobs"]["test"]["services"]["postgres"];
    assert_eq!(service["image"], "ghcr.io/acme/postgres:17");
    assert_eq!(service["credentials"]["username"], "${{ github.actor }}");
    assert_eq!(
        service["credentials"]["password"],
        "${{ secrets.GITHUB_TOKEN }}"
    );
}

#[test]
fn circleci_gets_them_as_the_images_auth() {
    let services = "{ postgres: { image: 'ghcr.io/acme/postgres:17', credentials: { username: acme-bot, password: $REGISTRY_PASSWORD } } }";
    let repo = fixture("circleci", services, "image: cimg/base:current\n");
    repo.generate();
    let docker = ["main.yml", "config.yml"]
        .iter()
        .map(|file| read(&repo, &format!(".circleci/{file}")))
        .find_map(|config| config["jobs"]["test"]["docker"].as_sequence().cloned())
        .expect("the test job's docker images");
    let service = docker
        .iter()
        .find(|image| image["image"] == "ghcr.io/acme/postgres:17")
        .expect("the service image");
    assert_eq!(service["auth"]["username"], "acme-bot");
    assert_eq!(service["auth"]["password"], "$REGISTRY_PASSWORD");
    // The job's own image has none.
    assert!(docker[0].get("auth").is_none(), "{docker:?}");
}

#[test]
fn changing_only_the_credentials_doesnt_rerun_the_job() {
    let image = "ghcr.io/acme/postgres:17@sha256:1111111111111111111111111111111111111111111111111111111111111111";
    let with = |credentials: &str| {
        if credentials.is_empty() {
            format!("{{ postgres: {{ image: '{image}' }} }}")
        } else {
            format!("{{ postgres: {{ image: '{image}', credentials: {credentials} }} }}")
        }
    };
    let repo = fixture("github", &with(""), "");
    repo.generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    for credentials in [
        GITHUB_CREDENTIALS,
        "{ username: '${{ secrets.REGISTRY_USER }}', password: '${{ secrets.REGISTRY_PASSWORD }}' }",
    ] {
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &job(&with(credentials), ""),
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

#[test]
fn a_password_must_reference_a_secret() {
    for (provider, image, credentials, expected) in [
        (
            "github",
            "",
            "{ username: bot, password: hunter2 }",
            "`password` must be a `${{ }}` expression, such as `${{ secrets.REGISTRY_PASSWORD }}`",
        ),
        (
            "github",
            "",
            "{ username: bot, password: 'pre${{ secrets.X }}' }",
            "`password` must be a `${{ }}` expression",
        ),
        (
            "circleci",
            "image: cimg/base:current\n",
            "{ username: bot, password: hunter2 }",
            "`password` must be an environment variable, such as `$REGISTRY_PASSWORD`",
        ),
        (
            "github",
            "",
            "{ username: bot }",
            "`credentials` needs a `username` and a `password`",
        ),
        (
            "github",
            "",
            "{ username: bot, password: '${{ secrets.X }}', token: x }",
            "unknown setting `token`",
        ),
    ] {
        let services = format!("{{ postgres: {{ version: '17', credentials: {credentials} }} }}");
        let repo = fixture(provider, &services, image);
        let error = repo.try_generate().expect_err(credentials);
        assert!(
            error.contains(expected),
            "{provider} {credentials}: {error}"
        );
    }
}

/// A service the config defines itself, under the top-level `services`, keeps its credentials
/// out of the hash too.
#[test]
fn a_top_level_services_credentials_dont_rerun_the_job() {
    let config = |credentials: &str| {
        format!(
            "provider: github\nservices:\n  db:\n    image: 'ghcr.io/acme/postgres:17@sha256:1111111111111111111111111111111111111111111111111111111111111111'\n{credentials}"
        )
    };
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(""))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "services: [db]\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo tests\n",
        )
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    repo.write(
        ".cigen/config.yml",
        &config("    credentials: { username: '${{ github.actor }}', password: '${{ secrets.GITHUB_TOKEN }}' }\n"),
    )
    .generate();
    let workflow = read(&repo, ".github/workflows/ci.yml");
    assert_eq!(
        workflow["jobs"]["test"]["services"]["db"]["credentials"]["username"],
        "${{ github.actor }}"
    );
    let sha = repo.commit("credentials");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&run), "{run}");
}

/// A top-level service's credentials reach each provider as written (CircleCI's `auth`), so
/// they're checked as the module's are.
#[test]
fn a_top_level_services_credentials_are_checked() {
    for (provider, credentials, expected) in [
        (
            "circleci",
            "{ username: bot, password: hunter2, extra: 1 }",
            "unknown setting `extra`",
        ),
        (
            "circleci",
            "{ username: bot, password: hunter2 }",
            "`password` must be an environment variable",
        ),
        (
            "github",
            "{ username: bot, password: hunter2 }",
            "`password` must be a `${{ }}` expression",
        ),
        (
            "github",
            "{ username: bot, password: ' ${{ secrets.X }}' }",
            "can't start or end with spaces",
        ),
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: {provider}\nservices:\n  db:\n    image: ghcr.io/acme/pg:17\n    credentials: {credentials}\n"
            ),
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: cimg/base:current\nservices: [db]\ninputs: \"src/**\"\nsteps:\n  - run: echo tests\n",
        )
        .write("src/index.js", "export const one = 1;\n");
        let error = repo.try_generate().expect_err(credentials);
        assert!(
            error.contains(expected) && error.contains("services.db.credentials"),
            "{provider} {credentials}: {error}"
        );
    }
}

/// The module checks the password without its surrounding spaces, so it writes it that way.
#[test]
fn the_modules_credentials_are_written_as_checked() {
    let services = "{ postgres: { image: 'ghcr.io/acme/postgres:17', credentials: { username: ' bot ', password: ' ${{ secrets.X }} ' } } }";
    let repo = fixture("github", services, "");
    repo.generate();
    let workflow = read(&repo, ".github/workflows/ci.yml");
    let credentials = &workflow["jobs"]["test"]["services"]["postgres"]["credentials"];
    assert_eq!(credentials["username"], "bot");
    assert_eq!(credentials["password"], "${{ secrets.X }}");
}
