//! `changed_from_main:` baselines in an HTTP pass store on CircleCI (#837), end to end against
//! the reference store (`crates/passstore`) in mockci. A push to `main` records each marked job's
//! baseline under a key of its own kind; a branch looks up the baseline at its merge base. Only a
//! push to the default branch writes one, which the store enforces whatever the config says, and
//! a run without a token looks nothing up, so its jobs run.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use cigen_passstore::{PassStore, Scope};
use support::fixture_repo::FixtureRepo;

const ORG: &str = "6f1c0a3e-0000-4000-8000-000000000001";
const PROJECT: &str = "6f1c0a3e-0000-4000-8000-0000000000aa";

const JOBS: &str = "workflows:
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

fn setup() -> (PassStore, FixtureRepo, Simulator) {
    let store = PassStore::start().unwrap();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\npass_store:\n  url: {}\n{JOBS}",
            store.url()
        ),
    )
    .write("src/test.sh", "echo test\n")
    .write("gateway/build.sh", "echo gateway 1\n")
    .generate();
    let name = repo.path().file_name().unwrap().to_string_lossy();
    store.add_circleci_project(ORG, PROJECT, &format!("github.com/mockci/{name}"));
    store.set_circleci_default_branch(PROJECT, "main");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .circleci_ids(ORG, PROJECT)
        .oidc_provider(store.oidc());
    (store, repo, sim)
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
    (report.job("setup").steps.iter())
        .map(|step| step.log.as_str())
        .collect()
}

fn left_out(report: &PipelineReport) -> bool {
    setup_log(report).contains("leaving out build_gateway, deploy_gateway (`changed_from_main`")
}

fn change_gateway(repo: &FixtureRepo, version: u32) {
    repo.write("gateway/build.sh", &format!("echo gateway {version}\n"));
}

/// The baselines the store holds: `(job, commit, scope)`.
fn baselines(store: &PassStore) -> Vec<(String, String, Scope)> {
    (store.passes().into_iter())
        .filter(|pass| pass.key.starts_with("cigen-baseline/"))
        .map(|pass| {
            let commit = pass.key.split('/').nth(4).unwrap().to_string();
            (pass.job, commit, pass.scope)
        })
        .collect()
}

#[test]
fn main_records_a_baseline_a_branch_that_changes_nothing_reads() {
    let (store, repo, mut sim) = setup();
    let first = repo.commit("initial");
    let main = push(&mut sim, &repo, "main");
    assert!(left_out(&main), "{main}");
    assert_eq!(
        baselines(&store),
        [("build_gateway".to_string(), first, Scope::Trusted)]
    );
    // No pass key is a baseline's, and the build didn't pass on `main`: it ran nowhere.
    assert!(
        (store.passes().iter())
            .all(|pass| pass.job != "build_gateway" || pass.key.starts_with("cigen-baseline/")),
        "{:?}",
        store.passes()
    );

    repo.switch("tests", true);
    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");
    let branch = push(&mut sim, &repo, "tests");
    assert!(branch.ran("test"), "{branch}");
    assert!(left_out(&branch), "{branch}");

    repo.switch("gateway-v2", true);
    change_gateway(&repo, 2);
    repo.commit("Gateway 2");
    let changed = push(&mut sim, &repo, "gateway-v2");
    assert!(
        changed.ran("build_gateway") && changed.ran("deploy_gateway"),
        "{changed}"
    );
}

/// A branch behind a `main` that has since changed the gateway reads the baseline at its own
/// merge base, not `main`'s latest.
#[test]
fn a_branch_behind_main_reads_the_baseline_at_its_merge_base() {
    let (_store, repo, mut sim) = setup();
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

/// A baseline is never a pass. `main` recorded one at exactly the hash this branch's build has,
/// for another commit: the build still runs, as no pass was recorded at that hash.
#[test]
fn a_baseline_at_the_same_hash_is_never_a_pass() {
    let (store, repo, mut sim) = setup();
    repo.commit("initial");
    push(&mut sim, &repo, "main");
    repo.switch("gateway-v2", true);
    change_gateway(&repo, 2);
    repo.commit("Gateway 2 on a branch");

    repo.switch("main", false);
    change_gateway(&repo, 2);
    let head = repo.commit("Gateway 2 on main");
    let main = push(&mut sim, &repo, "main");
    assert!(!main.ran("build_gateway"), "{main}");
    assert!(
        baselines(&store)
            .iter()
            .any(|(_, commit, _)| *commit == head),
        "{:?}",
        store.passes()
    );

    repo.switch("gateway-v2", false);
    let branch = push(&mut sim, &repo, "gateway-v2");
    assert_eq!(
        branch.job("build_gateway").result,
        Outcome::Success,
        "{branch}"
    );
    assert!(
        (branch.job("build_gateway").steps.iter()).any(|step| step.log.contains("gateway 2")),
        "the build ran its steps\n{branch}"
    );
}

/// Only a push to `main` writes a baseline, and the store enforces it: a branch whose config
/// claims to be `main` still records nothing, so `main` at that commit runs its jobs' checks
/// against no baseline.
#[test]
fn a_branch_writes_no_baseline_even_claiming_to_be_main() {
    let (store, repo, mut sim) = setup();
    repo.commit("initial");
    push(&mut sim, &repo, "main");
    let before = baselines(&store);

    repo.switch("tests", true);
    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");
    push(&mut sim, &repo, "tests");
    assert_eq!(baselines(&store), before);

    // The branch edits its setup config to tell `cigen baseline` it's `main`.
    let config = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
    let edited = config.replace("--branch \"$cigen_branch\"", "--branch main");
    assert_ne!(edited, config);
    repo.write(".circleci/config.yml", &edited);
    change_gateway(&repo, 3);
    repo.commit("Claim to be main");
    let records = store.record_requests();
    let claimed = push(&mut sim, &repo, "tests");
    assert!(
        store.record_requests() > records,
        "the branch sent its record\n{claimed}"
    );
    assert!(
        setup_log(&claimed)
            .contains("baseline failed: the store answered the record of `cigen-baseline/"),
        "{claimed}"
    );
    assert!(setup_log(&claimed).contains("with 403"), "{claimed}");
    assert_eq!(baselines(&store), before);
}

/// No token (a project whose jobs get none, or a fork build) looks nothing up: the jobs run.
#[test]
fn no_token_or_a_fork_runs_the_chain() {
    let (_store, repo, mut sim) = setup();
    repo.commit("initial");
    push(&mut sim, &repo, "main");
    repo.switch("tests", true);
    repo.write("src/test.sh", "echo test 2\n");
    repo.commit("A test");

    let mut tokenless = Simulator::new(repo.path()).unwrap();
    tokenless
        .runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .circleci_ids(ORG, PROJECT);
    let branch = push(&mut tokenless, &repo, "tests");
    assert!(
        branch.ran("build_gateway") && branch.ran("deploy_gateway"),
        "{branch}"
    );
    assert!(
        setup_log(&branch).contains("no OIDC token for the pass store"),
        "{branch}"
    );

    sim.fork_pull_requests(true);
    let fork = Event::PullRequest {
        number: 1,
        head: "tests".into(),
        base: "main".into(),
        sha: repo.rev("HEAD"),
    };
    let report = sim.run_circleci(&fork).expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    assert!(
        report.ran("build_gateway") && report.ran("deploy_gateway"),
        "{report}"
    );
}
