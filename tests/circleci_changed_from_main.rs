//! `changed_from_main:` on CircleCI (#836), end to end in mockci: a gateway's build and deploy
//! run on every commit of a branch that changes the gateway, compared with the state at the
//! branch's merge base with `main` that a push to `main` recorded (its baseline). Other branches,
//! and `main` itself, leave them out.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Test, command: sh src/test.sh }
      build_gateway:
        image: cimg/base:current
        inputs: ['gateway/**']
        changed_from_main: true
        steps:
          - run: { name: Build, command: sh gateway/build.sh }
      deploy_gateway:
        image: cimg/base:current
        needs: [build_gateway]
        changed_from_main: true
        steps:
          - run: { name: Deploy, command: echo deploy }
";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/test.sh", "echo test\n")
        .write("gateway/build.sh", "echo gateway 1\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim
}

/// Pushes the checked-out branch's head and runs its pipeline, which must pass.
fn push(sim: &mut Simulator, repo: &FixtureRepo, branch: &str) -> PipelineReport {
    let event = Event::Push {
        branch: branch.into(),
        sha: repo.rev("HEAD"),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

fn setup_log(report: &PipelineReport) -> String {
    report
        .job("setup")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

fn left_out(report: &PipelineReport) -> bool {
    setup_log(report).contains("leaving out build_gateway, deploy_gateway (`changed_from_main`")
}

fn change_gateway(repo: &FixtureRepo, version: u32) {
    repo.write("gateway/build.sh", &format!("echo gateway {version}\n"));
}

#[test]
fn a_branch_that_changes_the_gateway_deploys_it_on_each_commit() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.commit("initial");
    let main = push(&mut sim, &repo, "main");
    assert!(left_out(&main), "main changes nothing from main\n{main}");
    assert!(
        setup_log(&main).contains("a push to main changes nothing from main"),
        "{main}"
    );

    repo.switch("gateway-v2", true);
    change_gateway(&repo, 2);
    repo.commit("Gateway 2");
    let first = push(&mut sim, &repo, "gateway-v2");
    assert!(
        first.ran("build_gateway") && first.ran("deploy_gateway"),
        "{first}"
    );

    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");
    let second = push(&mut sim, &repo, "gateway-v2");
    // The deploy runs for this commit too (and holds the build it needs, as any running job does).
    assert!(second.ran("deploy_gateway"), "{second}");
    assert!(!left_out(&second), "{second}");
}

#[test]
fn a_branch_that_leaves_the_gateway_alone_leaves_it_out() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.commit("initial");
    push(&mut sim, &repo, "main");
    repo.switch("tests", true);
    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");
    let branch = push(&mut sim, &repo, "tests");
    assert!(branch.ran("test"), "{branch}");
    assert!(left_out(&branch), "{branch}");
    assert!(
        setup_log(&branch)
            .contains("their inputs are as they were at the branch's merge base with main"),
        "{branch}"
    );
}

/// A branch behind a `main` that has since changed the gateway still has the gateway it started
/// from. Compared with `main`'s latest baseline, it would deploy that older gateway.
#[test]
fn a_branch_behind_main_that_changed_the_gateway_leaves_it_out() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.commit("initial");
    push(&mut sim, &repo, "main");
    repo.switch("tests", true);
    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");

    repo.switch("main", false);
    change_gateway(&repo, 2);
    repo.commit("Gateway 2");
    push(&mut sim, &repo, "main");

    repo.switch("tests", false);
    let behind = push(&mut sim, &repo, "tests");
    assert!(left_out(&behind), "{behind}");
}

/// No baseline at the merge base (`main` never ran a pipeline for it): the chain runs.
#[test]
fn no_baseline_runs_the_chain() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.commit("initial");
    repo.switch("tests", true);
    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");
    let branch = push(&mut sim, &repo, "tests");
    assert!(
        branch.ran("build_gateway") && branch.ran("deploy_gateway"),
        "{branch}"
    );
}

/// A baseline is never a pass. `main` recorded one at exactly the hash this branch's build has,
/// for another commit: the build still runs, as no pass was recorded at that hash.
#[test]
fn a_baseline_at_the_same_hash_is_never_a_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.commit("initial");
    push(&mut sim, &repo, "main");
    repo.switch("gateway-v2", true);
    change_gateway(&repo, 2);
    repo.commit("Gateway 2 on a branch");

    repo.switch("main", false);
    change_gateway(&repo, 2);
    repo.commit("Gateway 2 on main");
    let main = push(&mut sim, &repo, "main");
    assert!(!main.ran("build_gateway"), "{main}");

    repo.switch("gateway-v2", false);
    let branch = push(&mut sim, &repo, "gateway-v2");
    assert_eq!(
        branch.job("build_gateway").result,
        Outcome::Success,
        "{branch}"
    );
    assert!(
        branch
            .job("build_gateway")
            .steps
            .iter()
            .any(|step| step.log.contains("gateway 2")),
        "the build ran its steps\n{branch}"
    );
}

/// Only a push to `main` records a baseline: a branch's pipeline, whose lookup found one, never
/// saves it again under its own commit.
#[test]
fn only_main_records_a_baseline() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.commit("initial");
    push(&mut sim, &repo, "main");
    repo.switch("tests", true);
    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");
    let branch = push(&mut sim, &repo, "tests");
    let log = setup_log(&branch);
    assert!(log.contains("No files to save"), "{log}");
}

fn error(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("gateway/build.sh", "echo gateway\n");
    repo.try_generate().unwrap_err()
}

#[test]
fn a_job_that_needs_a_marked_job_must_be_marked() {
    let unmarked = CONFIG.replace(
        "        needs: [build_gateway]\n        changed_from_main: true\n",
        "        needs: [build_gateway]\n",
    );
    let error = error(&unmarked);
    assert!(
        error.contains("job `deploy_gateway` needs `build_gateway`, which has `changed_from_main`, but `deploy_gateway` doesn't"),
        "{error}"
    );
}

/// A deploy that uses only what the build pushed waits for it with `after`, so a later commit
/// on the branch reuses the build's pass and still deploys.
#[test]
fn a_deploy_after_the_build_reuses_its_pass() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &CONFIG.replace(
            "        needs: [build_gateway]\n",
            "        after: [build_gateway]\n",
        ),
    )
    .write("src/test.sh", "echo test\n")
    .write("gateway/build.sh", "echo gateway 1\n")
    .generate();
    let mut sim = simulator(&repo);
    repo.commit("initial");
    push(&mut sim, &repo, "main");
    repo.switch("gateway-v2", true);
    change_gateway(&repo, 2);
    repo.commit("Gateway 2");
    let first = push(&mut sim, &repo, "gateway-v2");
    assert!(
        first.ran("build_gateway") && first.ran("deploy_gateway"),
        "{first}"
    );
    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");
    let second = push(&mut sim, &repo, "gateway-v2");
    assert!(!second.ran("build_gateway"), "{second}");
    assert!(second.ran("deploy_gateway"), "{second}");
}

#[test]
fn a_marked_job_needs_inputs_or_a_marked_need() {
    let alone = CONFIG.replace("        needs: [build_gateway]\n", "");
    let error = error(&alone);
    assert!(
        error.contains("job `deploy_gateway` has `changed_from_main` but no inputs, and needs no job that has it"),
        "{error}"
    );
}

#[test]
fn github_a_pass_store_and_always_run_are_refused() {
    let github = CONFIG.replace("provider: circleci", "provider: github");
    assert!(
        error(&github).contains("which GitHub Actions doesn't support yet, only CircleCI does"),
        "{}",
        error(&github)
    );
    let store = format!("pass_store: {{ url: 'https://passes.example.com' }}\n{CONFIG}");
    assert!(
        error(&store).contains("whose baselines are read from CircleCI's cache"),
        "{}",
        error(&store)
    );
    let always = CONFIG.replace(
        "        inputs: ['gateway/**']\n",
        "        inputs: ['gateway/**']\n        always_run: true\n",
    );
    assert!(
        error(&always).contains("has `changed_from_main` and `always_run`"),
        "{}",
        error(&always)
    );
}

/// What `cigen baseline` writes where it can't know a merge base: keys nothing is saved under.
#[test]
fn a_fork_or_a_tag_looks_up_no_baseline() {
    let repo = fixture();
    repo.commit("initial");
    std::fs::create_dir_all(repo.path().join("hashes")).unwrap();
    std::fs::write(repo.path().join("hashes/build_gateway"), "abc\n").unwrap();
    for (args, env) in [
        (
            vec!["--branch", "feature"],
            Some(("CIRCLE_PR_USERNAME", "someone")),
        ),
        (vec!["--tag", "v1"], None),
    ] {
        let out = repo.path().join("out");
        let mut command = support::cigen();
        command
            .args(["baseline", "--out"])
            .arg(&out)
            .args(["--hash-dir", "hashes"])
            .args(&args)
            .arg("build_gateway")
            .current_dir(repo.path())
            .env_remove("CIRCLE_PR_USERNAME")
            .env_remove("CIRCLE_PR_REPONAME");
        if let Some((name, value)) = env {
            command.env(name, value);
        }
        command.assert().success();
        let key = std::fs::read_to_string(out.join("keys/build_gateway")).unwrap();
        assert!(key.starts_with("none-"), "{args:?}: {key}");
        assert!(!out.join("record/build_gateway").exists(), "{args:?}");
        std::fs::remove_dir_all(&out).unwrap();
    }
}
