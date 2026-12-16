//! Build jobs in two workflows that push one image (#868): allowed when they're the same build,
//! the whole job as expanded but for its id and workflow, with the jobs they need the same in
//! turn. Each workflow's jobs then run in the image their own workflow's build pushed or found.
//! Any difference keeps the overwrite error: two images under one tag would let a job skip on a
//! pass made with the other.

mod support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

/// The builds, as each workflow writes them: `<prefix>build_base`, and `<prefix>build_tools` on it,
/// which also needs `<prefix>fetch_sources`, a job that pushes no image.
fn builds(prefix: &str) -> String {
    format!(
        "      {prefix}build_base:
        image: cimg/base:current
        inputs:
          - docker/base/**
          - command: sh scripts/image_tag.sh base
            name: BASE_TAG
        image_output: {{ name: example/base, tag: 'base-{{BASE_TAG}}-{{arch}}' }}
        env: {{ BUILD_KIND: base }}
        steps:
          - run: echo \"pushing $CIGEN_IMAGE\"
      {prefix}fetch_sources:
        image: cimg/base:current
        inputs: ['docker/tools/**']
        steps:
          - run: echo fetching v1
      {prefix}build_tools:
        image: cimg/base:current
        needs: [{prefix}build_base, {prefix}fetch_sources]
        inputs:
          - docker/tools/**
          - command: sh scripts/image_tag.sh tools
            name: TOOLS_TAG
        image_output: {{ name: example/tools, tag: 'tools-{{TOOLS_TAG}}-{{arch}}' }}
        env: {{ BUILD_KIND: tools }}
        steps:
          - run: echo \"pushing $CIGEN_IMAGE with --build-arg VARIANT=full\"
"
    )
}

/// `ci` runs by default, `maintenance` with the `maintenance` parameter; each builds the images.
fn config(ci_builds: &str, maintenance_builds: &str) -> String {
    format!(
        "provider: circleci
circleci:
  parameters:
    maintenance: {{ type: boolean, default: false }}
workflows:
  ci:
    run_when: [{{ parameter: maintenance, equals: false }}]
    jobs:
{ci_builds}      test:
        image: {{ built_by: build_tools }}
        inputs: ['src/**']
        steps:
          - run: echo testing
  maintenance:
    run_when: [{{ parameter: maintenance, equals: true }}]
    jobs:
{maintenance_builds}      update_packages:
        image: {{ built_by: maint_build_tools }}
        steps:
          - run: echo updating
"
    )
}

fn same() -> String {
    config(&builds(""), &builds("maint_"))
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write(
            "scripts/image_tag.sh",
            "cksum < docker/$1/Dockerfile | cut -d ' ' -f 1\n",
        )
        .write("docker/base/Dockerfile", "FROM debian\n")
        .write("docker/tools/Dockerfile", "FROM example/base\n")
        .write("src/app.txt", "one\n");
    repo
}

/// The same builds in both workflows generate, each job's `built_by` naming its own workflow's
/// build, and each workflow's job runs in the one tag.
#[test]
fn the_same_build_in_two_workflows_pushes_one_image() {
    let repo = repo(&same());
    repo.generate();
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let main: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let entries = main["workflows"]["maintenance"]["jobs"]
        .as_sequence()
        .unwrap();
    let requires = entries
        .iter()
        .find_map(|entry| entry.get("update_packages"))
        .map(|entry| serde_yaml::to_string(&entry["requires"]).unwrap())
        .unwrap_or_default();
    assert_eq!(requires.trim(), "- maint_build_tools", "{entries:?}");
    let sha = repo.commit("initial");

    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    let push = Event::Push {
        branch: "main".into(),
        sha,
    };
    let ci = sim.run_circleci(&push).unwrap();
    assert_eq!(ci.job("test").result, Outcome::Success, "{ci}");
    let mut parameters = serde_json::Map::new();
    parameters.insert("maintenance".into(), true.into());
    let maintenance = sim.run_circleci_with(&push, parameters).unwrap();
    assert_eq!(
        maintenance.job("update_packages").result,
        Outcome::Success,
        "{maintenance}"
    );
    let image = |report: &cigen_mockci::PipelineReport, job: &str| {
        report.job(job).image.clone().expect("a docker image")
    };
    assert!(
        image(&ci, "test").starts_with("example/tools:tools-"),
        "{ci}"
    );
    assert_eq!(image(&ci, "test"), image(&maintenance, "update_packages"));
}

fn refused(config: &str) -> String {
    repo(config).try_generate().unwrap_err()
}

/// One env var, one step, a build argument, or a difference in a build they need, in either copy:
/// two images under one tag, so it's refused.
#[test]
fn any_difference_keeps_the_overwrite_error() {
    let maintenance = builds("maint_");
    for (case, from, to) in [
        (
            "an env var",
            "env: { BUILD_KIND: tools }",
            "env: { BUILD_KIND: tools, EXTRA: '1' }",
        ),
        (
            "a step",
            "          - run: echo \"pushing $CIGEN_IMAGE with",
            "          - run: echo prepare\n          - run: echo \"pushing $CIGEN_IMAGE with",
        ),
        ("a build argument", "VARIANT=full", "VARIANT=slim"),
        (
            "a needed build",
            "env: { BUILD_KIND: base }",
            "env: { BUILD_KIND: base2 }",
        ),
        // Only the comparison of what the build needs sees this one: the job pushes no image.
        ("a needed job", "echo fetching v1", "echo fetching v2"),
    ] {
        assert!(maintenance.contains(from), "{case}");
        let changed = maintenance.replacen(from, to, 1);
        for config in [config(&builds(""), &changed), config(&changed, &builds(""))] {
            let error = refused(&config);
            assert!(error.contains("both push"), "{case}: {error}");
        }
    }
}

/// Two copies in one workflow are still refused, however alike.
#[test]
fn the_same_build_twice_in_one_workflow_is_refused() {
    let config = config(&(builds("") + &builds("again_")), &builds("maint_"));
    let error = refused(&config);
    assert!(
        error.contains("jobs `again_build_base` and `build_base` both push")
            || error.contains("jobs `build_base` and `again_build_base` both push"),
        "{error}"
    );
}

/// Both copies run a module: with the same settings they're the same build, and settings that
/// differ in either copy are two images under one tag.
#[test]
fn a_module_setting_counts() {
    let with = |prefix: &str, components: &str| {
        builds(prefix).replacen(
            "        env: { BUILD_KIND: tools }",
            &format!(
                "        modules:\n          - rust: {{ components: [{components}] }}\n        env: {{ BUILD_KIND: tools }}"
            ),
            1,
        )
    };
    let rust = |config: &str| {
        let repo = repo(config);
        repo.write(
            "Cargo.toml",
            "[package]\nname = \"tools\"\nversion = \"0.1.0\"\n",
        )
        .write("Cargo.lock", "version = 4\n")
        .write("src/main.rs", "fn main() {}\n");
        repo
    };
    rust(&config(&with("", "clippy"), &with("maint_", "clippy")))
        .try_generate()
        .expect("the same module settings in both copies");
    for (ci, maintenance) in [("clippy", "rustfmt"), ("rustfmt", "clippy")] {
        let error = rust(&config(&with("", ci), &with("maint_", maintenance)))
            .try_generate()
            .unwrap_err();
        assert!(
            error.contains("both push"),
            "{ci} and {maintenance}: {error}"
        );
    }
}
