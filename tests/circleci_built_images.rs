//! Images built in the workflow on CircleCI: a build job's `image_output` and a job that runs in
//! its image (`image: { built_by }`). The setup job's plan fills in each tag from the build job's
//! named command input and its hash, a parent image's change reaches the child's tag and the
//! job that runs in it, and a tag the plan can't fill in fails the setup job.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

/// A base image tagged by the project's own script, a child image built on it and tagged by its
/// cigen hash, and a test job that runs in the child.
const CONFIG: &str = "provider: circleci
workflows:
  ci:
    jobs:
      build_base:
        image: cimg/base:current
        inputs:
          - docker/base/**
          - command: sh scripts/image_tag.sh base
            name: BASE_TAG
        image_output: { name: example/base, tag: 'base-{BASE_TAG}-{arch}' }
        steps:
          - run: echo \"pushing $CIGEN_IMAGE\"
      build_ci:
        image: cimg/base:current
        needs: [build_base]
        inputs: ['docker/ci/**']
        image_output: { name: example/ci, tag: 'ci-{hash}' }
        steps:
          - run: echo \"pushing $CIGEN_IMAGE\"
      test:
        image: { built_by: build_ci }
        inputs: ['src/**']
        steps:
          - run: echo testing
";

/// The project's own tag for the base image: its Dockerfile's checksum.
const TAG_SCRIPT: &str = "cksum < docker/base/Dockerfile | cut -d ' ' -f 1\n";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("scripts/image_tag.sh", TAG_SCRIPT)
        .write("docker/base/Dockerfile", "FROM debian\n")
        .write("docker/ci/Dockerfile", "FROM example/base\n")
        .write("src/app.txt", "one\n")
        .write("README.md", "readme\n")
        .generate();
    repo
}

/// A registry that knows only the build jobs' own image, not the shared stand-in's every image:
/// a job that looked its built image's tag up would find nothing, and never skip.
fn simulator(repo: &FixtureRepo) -> Simulator {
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
    sim
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

fn log(report: &PipelineReport, job: &str) -> String {
    report
        .job(job)
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

/// What a build job's step said it pushed.
fn pushed(report: &PipelineReport, job: &str) -> String {
    let log = log(report, job);
    let line = log
        .lines()
        .find_map(|line| line.trim().strip_prefix("pushing "))
        .unwrap_or_else(|| panic!("{job} pushed nothing: {report}"));
    line.to_string()
}

fn image(report: &PipelineReport, job: &str) -> String {
    report
        .job(job)
        .image
        .clone()
        .expect("a CircleCI job's image")
}

#[test]
fn each_tag_is_filled_in_and_a_parent_change_reaches_the_child_and_its_user() {
    let repo = fixture();
    let first = repo.commit("initial");
    let mut sim = simulator(&repo);

    let report = run(&mut sim, &first);
    for job in ["setup", "build_base", "build_ci", "test"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{job}: {report}");
    }
    let base = pushed(&report, "build_base");
    let tag = std::process::Command::new("sh")
        .arg("-c")
        .arg(TAG_SCRIPT)
        .current_dir(repo.path())
        .output()
        .unwrap();
    let tag = String::from_utf8(tag.stdout).unwrap();
    assert_eq!(base, format!("example/base:base-{}-amd64", tag.trim()));
    let child = pushed(&report, "build_ci");
    let hash = child
        .strip_prefix("example/ci:ci-")
        .expect("the child's reference");
    assert!(
        hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()),
        "{child}"
    );
    assert_eq!(image(&report, "test"), child, "{report}");

    // An unrelated change: nothing runs.
    repo.write("README.md", "changed\n");
    let readme = repo.commit("readme");
    let report = run(&mut sim, &readme);
    for job in ["build_base", "build_ci", "test"] {
        assert!(!report.ran(job), "{job} skips: {report}");
    }

    // Only the job's own input: it runs in the image the skipped build pushed before.
    repo.write("src/app.txt", "two\n");
    let source = repo.commit("source");
    let report = run(&mut sim, &source);
    assert!(
        !report.ran("build_base") && !report.ran("build_ci"),
        "{report}"
    );
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");
    assert_eq!(image(&report, "test"), child, "{report}");

    // The parent image's input: all three run, with new tags.
    repo.write("docker/base/Dockerfile", "FROM debian:13\n");
    let parent = repo.commit("parent");
    let report = run(&mut sim, &parent);
    for job in ["build_base", "build_ci", "test"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{job}: {report}");
    }
    assert_ne!(pushed(&report, "build_base"), base, "{report}");
    let new_child = pushed(&report, "build_ci");
    assert_ne!(new_child, child, "{report}");
    assert_eq!(image(&report, "test"), new_child, "{report}");
}

#[test]
fn a_tag_the_plan_cant_fill_in_fails_the_setup_job() {
    let repo = fixture();
    repo.write("scripts/image_tag.sh", "exit 3\n");
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &sha);
    assert_eq!(report.job("setup").result, Outcome::Failure, "{report}");
    assert!(
        log(&report, "setup").contains("can't fill in the tags of the images"),
        "{report}"
    );
    assert!(!report.ran("test"), "{report}");
}

fn load_error(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config);
    match cigen::config::load(&repo.path().join(".cigen")) {
        Ok(_) => panic!("loaded: {config}"),
        Err(errors) => format!("{errors:?}"),
    }
}

#[test]
fn a_built_by_or_image_output_cigen_cant_use_is_an_error() {
    let unknown = CONFIG.replace("built_by: build_ci", "built_by: build_nope");
    assert!(load_error(&unknown).contains("there's no job `build_nope`"));

    let no_output = CONFIG
        .replace("built_by: build_ci", "built_by: build_base")
        .replace(
            "        image_output: { name: example/base, tag: 'base-{BASE_TAG}-{arch}' }\n",
            "",
        );
    assert!(load_error(&no_output).contains("has no `image_output`"));

    let placeholder = CONFIG.replace("'ci-{hash}'", "'ci-{OTHER}'");
    assert!(load_error(&placeholder).contains("`{OTHER}`"));

    let colon = CONFIG.replace("name: example/ci,", "name: 'example/ci:x',");
    assert!(load_error(&colon).contains("without a tag"));

    // Two build jobs pushing one reference: no `{hash}` or `{arch}` sets them apart.
    let twice = CONFIG
        .replace("'base-{BASE_TAG}-{arch}'", "'shared-{arch}'")
        .replace("'ci-{hash}'", "'shared-{arch}'")
        .replace("name: example/ci,", "name: example/base,");
    let error = load_error(&twice);
    assert!(
        error.contains("both push `example/base:shared-amd64`"),
        "{error}"
    );

    let github = CONFIG.replace("provider: circleci", "provider: github");
    assert!(load_error(&github).contains("only CircleCI supports"));
}

#[test]
fn a_build_job_cigen_cant_hash_is_refused() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &CONFIG.replace(
            "      build_base:\n        image: cimg/base:current\n",
            "      build_base:\n        image: cimg/base:current\n        always_run: true\n",
        ),
    );
    let error = repo.try_generate().expect_err("generates");
    assert!(
        error.contains("job `build_base` builds an image (`image_output`), but it always runs"),
        "{error}"
    );
}

#[test]
fn a_job_on_arm_in_an_amd64_image_is_warned_about() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &CONFIG.replace(
            "        image: { built_by: build_ci }\n",
            "        image: { built_by: build_ci }\n        circleci: { resource_class: arm.medium }\n",
        ),
    );
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("job `test` runs on arm64 in the image `build_ci` builds on amd64"),
        "{text}"
    );
}

/// A job that runs in an image a flag-gated job builds must wait for the same flags: with the
/// build left out after a change, nothing would push the tag the job pulls.
#[test]
fn a_gated_build_needs_gated_users() {
    let gated = CONFIG
        .replace(
            "provider: circleci\n",
            "provider: circleci\nflags:\n  weekly: { parameter: weekly }\n",
        )
        .replace(
            "        inputs: ['docker/ci/**']\n",
            "        inputs: ['docker/ci/**']\n        run_if_flag: weekly\n",
        );
    let error = load_error(&gated);
    assert!(
        error.contains(
            "job `test` runs in the image `build_ci` builds, which runs only with flag weekly, but `test` can run without it"
        ),
        "{error}"
    );

    let matching = gated.replace(
        "        image: { built_by: build_ci }\n",
        "        image: { built_by: build_ci }\n        run_if_flag: weekly\n",
    );
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &matching)
        .write("docker/base/Dockerfile", "FROM alpine\n")
        .write("scripts/image_tag.sh", TAG_SCRIPT);
    repo.generate();
}
