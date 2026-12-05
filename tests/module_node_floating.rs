//! A loose Node version end to end, in mockci (#115): on GitHub a new release in Node's index
//! that the version takes in reruns the job, and a run that couldn't reach the index records a
//! pass no later run matches. On CircleCI the job's image, with an exact tag, decides: a new tag
//! reruns the job, and a new release in the index doesn't.

mod support;

use cigen_mockci::{Event, PipelineReport, Simulator};
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture(provider: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: {image}\nmodules:\n  - node: {{ install: false, cache: false, package_manager: npm }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo tested\n"
            ),
        )
        .write(".nvmrc", "22\n")
        .write("package.json", "{ \"name\": \"demo\" }\n")
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    repo
}

/// Writes an `index.json` listing `versions`, newest first, all LTS releases of 22.
fn publish(dist: &Path, versions: &[&str]) {
    let entries: Vec<serde_json::Value> = versions
        .iter()
        .map(
            |version| serde_json::json!({ "version": version, "date": "2024-10-29", "lts": "Jod" }),
        )
        .collect();
    std::fs::write(
        dist.join("index.json"),
        serde_json::to_string(&entries).unwrap(),
    )
    .unwrap();
}

fn index_at(sim: &mut Simulator, dist: &Path) {
    sim.runner_env("CIGEN_NODE_DIST_URL", &format!("file://{}", dist.display()));
}

fn github_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("actions/setup-node", []);
    sim
}

#[test]
fn github_reruns_when_a_new_release_matches_the_loose_version() {
    let repo = fixture("github", "ubuntu-latest");
    let mut sim = github_simulator(&repo);
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.11.0"]);
    index_at(&mut sim, dist.path());
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // Node 22.12.0 ships; nothing in the repository changes.
    publish(dist.path(), &["v22.12.0", "v22.11.0"]);
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "a new Node 22 must rerun the job\n{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

#[test]
fn github_never_matches_a_pass_recorded_offline() {
    let repo = fixture("github", "ubuntu-latest");
    let mut sim = github_simulator(&repo);
    let missing = tempfile::tempdir().unwrap();
    index_at(&mut sim, missing.path());
    let sha = repo.commit("initial");
    let offline = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&offline), "{offline}");
    let offline = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&offline), "offline, every run runs\n{offline}");

    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.11.0"]);
    index_at(&mut sim, dist.path());
    let online = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&online),
        "a pass recorded offline must not match a resolved hash\n{online}"
    );
}

fn circleci_run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    sim.run_circleci(&event).expect("run the pipeline")
}

#[test]
fn circleci_reruns_on_a_new_image_tag_and_not_on_a_new_release() {
    let repo = fixture("circleci", "cimg/node:22.11.0");
    let mut sim = simulator(&repo);
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.11.0"]);
    index_at(&mut sim, dist.path());
    let sha = repo.commit("initial");
    assert!(circleci_run(&mut sim, &sha).ran("test"));
    assert!(!circleci_run(&mut sim, &sha).ran("test"));

    // The image, not the index, decides which Node runs.
    publish(dist.path(), &["v22.12.0", "v22.11.0"]);
    let report = circleci_run(&mut sim, &sha);
    assert!(!report.ran("test"), "{report}");

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &std::fs::read_to_string(repo.path().join(".cigen/workflows/ci/jobs/test.yml"))
            .unwrap()
            .replace("cimg/node:22.11.0", "cimg/node:22.12.0"),
    )
    .generate();
    let newer = repo.commit("Node 22.12.0");
    let report = circleci_run(&mut sim, &newer);
    assert!(
        report.ran("test"),
        "a new image must rerun the job\n{report}"
    );
}

/// What `setup-node` was given in the test job, from its stub's log (`with.<input>: <value>`).
fn setup_node_input(run: &cigen_mockci::RunReport, input: &str) -> Option<String> {
    let prefix = format!("with.{input}: ");
    run.job("test")
        .step("Set up Node")
        .log
        .lines()
        .find_map(|line| line.strip_prefix(&prefix).map(str::to_string))
}

#[test]
fn github_installs_the_release_the_hash_names() {
    let repo = fixture("github", "ubuntu-latest");
    let mut sim = github_simulator(&repo);
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.12.0", "v22.11.0"]);
    index_at(&mut sim, dist.path());
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run));
    assert_eq!(
        setup_node_input(&run, "node-version").as_deref(),
        Some("22.12.0"),
        "setup-node must install the release the hash names, not the newest in its own manifest\n{run}"
    );
    // Not the file as well, which makes setup-node warn that it got both.
    assert_eq!(
        setup_node_input(&run, "node-version-file").as_deref(),
        Some(""),
        "{run}"
    );

    // Offline the hash is used once, so the job runs, and setup-node reads `.nvmrc` itself.
    let missing = tempfile::tempdir().unwrap();
    index_at(&mut sim, missing.path());
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "{run}");
    assert_eq!(setup_node_input(&run, "node-version").as_deref(), Some(""));
    assert_eq!(
        setup_node_input(&run, "node-version-file").as_deref(),
        Some(".nvmrc")
    );
}

/// A planned job with `version: '22'`. The planner reads Node's index from the runner's
/// `CIGEN_NODE_DIST_URL`; the job reads `later`, as if a release shipped after the plan.
fn planned_fixture(later: &Path) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "image: ubuntu-latest\nmodules:\n  - node: {{ version: '22', install: false, cache: false, package_manager: npm }}\ninputs: \"src/**\"\nenv:\n  CIGEN_NODE_DIST_URL: file://{}\nsteps:\n  - run:\n      name: Run tests\n      command: echo tested\n",
            later.display()
        ),
    )
    .write("package.json", "{ \"name\": \"demo\" }\n")
    .write("src/index.js", "export const one = 1;\n")
    .generate();
    repo
}

#[test]
fn a_planned_job_installs_the_release_its_plan_hashed() {
    let planned = tempfile::tempdir().unwrap();
    publish(planned.path(), &["v22.11.0"]);
    let later = tempfile::tempdir().unwrap();
    publish(later.path(), &["v22.12.0", "v22.11.0"]);
    let repo = planned_fixture(later.path());
    let mut sim = github_simulator(&repo);
    index_at(&mut sim, planned.path());
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, cigen_mockci::Outcome::Success, "{run}");
    assert!(job.ran("Run tests"), "{run}");
    assert_eq!(
        setup_node_input(&run, "node-version").as_deref(),
        Some("22.11.0"),
        "a planned job must install the release its plan hashed\n{run}"
    );
    let hash_log = &job.step("Compute source hash").log;
    assert!(
        !hash_log.contains("This is a cigen bug"),
        "the job's hash must be the plan's\n{run}"
    );

    // The pass is recorded under the plan's hash, so the next plan skips the job.
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(
        run.job("test").result,
        cigen_mockci::Outcome::Skipped,
        "{run}"
    );
}

/// The version changed without regenerating: the hash step names its output by the module's
/// path, not the version, so setup-node still installs the release the new hash names, and the
/// pass it records is for that release.
#[test]
fn a_version_file_bumped_without_regenerating_installs_the_new_release() {
    let repo = fixture("github", "ubuntu-latest");
    let mut sim = github_simulator(&repo);
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.12.0", "v20.18.1"]);
    index_at(&mut sim, dist.path());
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // Loose to loose, then loose to exact: neither is in the generated workflow.
    for (version, release) in [("20", "20.18.1"), ("22.12.0", "22.12.0")] {
        repo.write(".nvmrc", &format!("{version}\n"));
        let bumped = repo.commit(&format!("Node {version}, not regenerated"));
        let run = sim.run(WORKFLOW, &push(&bumped)).unwrap();
        assert!(tests_ran(&run), "{version}\n{run}");
        // The generated steps read the file, so they don't change: no stale-config warning.
        assert!(
            !run.to_string()
                .contains("was generated with modules digest"),
            "{version}\n{run}"
        );
        assert_eq!(
            setup_node_input(&run, "node-version").as_deref(),
            Some(release),
            "{version}\n{run}"
        );
    }
    // Back to `22`: the first run's inputs and release, so its pass matches.
    repo.write(".nvmrc", "22\n");
    let back = repo.commit("Node 22 again");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&back)).unwrap()));
}

/// `cigen hash` itself warns about each planned release the job didn't take: one for a version
/// the job doesn't have, one for a tag outside the version, and none for a tag it took.
#[test]
fn cigen_hash_warns_about_planned_releases_it_didnt_take() {
    let repo = fixture("github", "ubuntu-latest");
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), &["v22.12.0", "v22.11.0"]);
    let hash = |releases: &str| {
        let output = assert_cmd::Command::cargo_bin("cigen")
            .unwrap()
            .current_dir(repo.path())
            .env(
                "CIGEN_NODE_DIST_URL",
                format!("file://{}", dist.path().display()),
            )
            .args(["hash", "--job", "test", "--node-releases", releases])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap() + &String::from_utf8(output.stderr).unwrap()
    };
    let wrong = hash(r#"{"23":"v23.0.0","22":"v21.0.0"}"#);
    assert!(
        wrong.contains(
            "the planner's Node release for `23` (v23.0.0) matches no Node version of this job"
        ),
        "{wrong}"
    );
    assert!(
        wrong.contains("the planner's Node release for `22` (v21.0.0) isn't a release `22` takes in, so this job resolved it to v22.12.0 itself"),
        "{wrong}"
    );
    let right = hash(r#"{"22":"v22.11.0"}"#);
    assert!(!right.contains("::warning"), "{right}");
}
