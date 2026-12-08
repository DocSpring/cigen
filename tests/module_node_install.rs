//! The release the `node` module's `setup-node` installs on GitHub (#115): the one the job's
//! hash names, the one its plan hashed under `skip: planner`, and a version file bumped without
//! regenerating; and `cigen hash`'s warnings about planned releases it didn't take.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::node_floating::{fixture, github_simulator, index_at, publish};
use support::skip::{WORKFLOW, push, tests_ran};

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
    if support::case_folding::planned_skips_refused() {
        return;
    }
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
        let mut command = assert_cmd::Command::cargo_bin("cigen").unwrap();
        for name in support::inherited_to_drop(&[]) {
            command.env_remove(name);
        }
        let output = command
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
