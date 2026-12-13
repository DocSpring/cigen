//! A producer's `artifacts:` on CircleCI, run in mockci: the producer packs its outputs and hands
//! them to the jobs that need it through the workspace, and saves them in a cache entry of their
//! own just before its pass marker, only when it records (DIRECTION.md, "Restoring a skipped
//! producer's outputs"). `circleci_restore_outputs.rs` covers a consumer of a skipped producer.

mod support;

use cigen_mockci::Outcome;
use support::circleci_outputs::{BUILDS, OUTPUTS, fixture, got, run, simulator};
use support::fixture_repo::FixtureRepo;

#[test]
fn a_changed_producer_hands_its_new_outputs_on() {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &repo.commit("initial"));
    assert_eq!(first.job("cigen_gate").result, Outcome::Success, "{first}");
    assert_eq!(got(&first), "one", "{first}");

    repo.write("src/version", "two\n");
    let second = run(&mut sim, &repo.commit("change the version"));
    assert!(second.ran("build") && second.ran("test"), "{second}");
    assert_eq!(got(&second), "two", "{second}");
}

#[test]
fn outputs_are_saved_before_the_marker() {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &repo.commit("initial"));
    let names: Vec<&str> = report
        .job("build")
        .steps
        .iter()
        .map(|step| step.name.as_str())
        .collect();
    let at = |name: &str| {
        names
            .iter()
            .position(|step| *step == name)
            .unwrap_or_else(|| panic!("build has no `{name}` step: {report}"))
    };
    assert!(at("Build") < at("Pack the job's outputs"), "{report}");
    assert!(at("Mark pass") < at("Save the job's outputs"), "{report}");
    assert!(at("Save the job's outputs") < at("Record pass"), "{report}");
    assert!(sim.cached_copy(OUTPUTS, 0).is_ok(), "{report}");
}

#[test]
fn a_missing_output_fails_the_producer_and_saves_nothing() {
    let repo = fixture("echo built nothing");
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &repo.commit("initial"));
    let build = report.job("build");
    assert_eq!(build.result, Outcome::Failure, "{report}");
    assert!(
        build
            .step("Pack the job's outputs")
            .log
            .contains("build lists dist in artifacts:"),
        "{report}"
    );
    assert!(!report.ran("test"), "{report}");
    assert!(sim.cached_copy(OUTPUTS, 0).is_err(), "{report}");
    assert!(
        sim.cached_copy("cigen-pass-v2-build-", 0).is_err(),
        "{report}"
    );
}

#[test]
fn a_fork_build_hands_its_outputs_on_and_saves_none() {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    // mockci doesn't model fork builds; CircleCI sets these only for a pull request from a fork.
    sim.runner_env("CIRCLE_PR_USERNAME", "someone-else");
    sim.runner_env("CIRCLE_PR_REPONAME", "fork");
    let report = run(&mut sim, &repo.commit("initial"));
    assert_eq!(got(&report), "one", "{report}");
    assert!(
        report
            .job("build")
            .steps
            .iter()
            .all(|step| step.name != "Save the job's outputs"),
        "{report}"
    );
    assert!(sim.cached_copy(OUTPUTS, 0).is_err(), "{report}");
}

/// A producer no job needs: when its outputs fail their check, its gate marker must never be
/// saved, or `cigen_gate` would pass with the job red.
#[test]
fn a_leaf_producer_whose_outputs_fail_fails_the_gate() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/workflows/ci/jobs/build.yml",
            "image: cimg/base:current\ninputs: \"src/**/*\"\nartifacts: [{path: dist}]\nsteps:\n  - run: echo built nothing\n",
        )
        .write("src/version", "one\n")
        .generate();
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &repo.commit("initial"));
    assert_eq!(report.job("build").result, Outcome::Failure, "{report}");
    assert_ne!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
}

/// The check before the scripts: an image without GNU tar fails with the fix, not a tar usage
/// error.
#[test]
fn an_image_without_gnu_tar_fails_with_the_fix() {
    let repo = fixture(BUILDS);
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let config: serde_yaml::Value = serde_yaml::from_str(&main).unwrap();
    let check = config["jobs"]["build"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find_map(|step| {
            let run = &step["run"];
            (run["name"].as_str() == Some("Check for bash and GNU tar"))
                .then(|| run["command"].as_str().unwrap().to_string())
        })
        .expect("build checks for bash and GNU tar");
    let bin = tempfile::tempdir().unwrap();
    let bash = which("bash");
    std::os::unix::fs::symlink(bash, bin.path().join("bash")).unwrap();
    let run_with = |tar: &str| {
        std::fs::write(bin.path().join("tar"), format!("#!/bin/sh\necho '{tar}'\n")).unwrap();
        std::fs::set_permissions(
            bin.path().join("tar"),
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        std::process::Command::new("/bin/sh")
            .args(["-c", &check])
            .env("PATH", bin.path())
            .output()
            .unwrap()
    };
    let busybox = run_with("tar (busybox) 1.36.1");
    assert!(!busybox.status.success());
    assert!(
        String::from_utf8_lossy(&busybox.stderr).contains("such as a cimg image"),
        "{busybox:?}"
    );
    assert!(run_with("tar (GNU tar) 1.35").status.success());
}

fn which(tool: &str) -> std::path::PathBuf {
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .map(|dir| dir.join(tool))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("no {tool} on PATH"))
}

/// A tag pipeline never records, so it saves no outputs, but it still hands them on.
#[test]
fn a_tag_pipeline_hands_its_outputs_on_and_saves_none() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    triggers:\n      pushes: [main]\n      tags: ['v**']\n    jobs:\n      \
         build:\n        image: cimg/base:current\n        inputs: ['src/**']\n        artifacts: [{path: dist}]\n        steps:\n          - run: { name: Build, command: mkdir -p dist && cp src/version dist/app.txt }\n      \
         test:\n        image: cimg/base:current\n        needs: [build]\n        inputs: ['tests/**']\n        steps:\n          - run: { name: Run tests, command: sh tests/test.sh }\n",
    )
    .write("src/version", "one\n")
    .write("tests/test.sh", "echo \"got: $(cat dist/app.txt)\"\n")
    .write(".gitignore", "dist/\n")
    .generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let event = cigen_mockci::Event::TagPush {
        tag: "v1.0.0".into(),
        sha,
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(got(&report), "one", "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    assert!(sim.cached_copy(OUTPUTS, 0).is_err(), "{report}");
}
