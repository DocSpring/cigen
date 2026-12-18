//! An HTTP pass-record store on CircleCI (`pass_store: { url }`), end to end against the
//! reference store (`crates/passstore`) in mockci's CircleCI mode. The setup job looks every
//! planned job up in one batch with the pipeline's V3 OIDC token; `cigen_gate` records the jobs
//! that passed. Only a pipeline of `main` writes trusted passes, a branch reads them, and every
//! way the store or the token can fail makes the jobs run.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use cigen_passstore::{Mode, PassStore, Scope};
use std::time::Duration;
use support::fixture_repo::FixtureRepo;

const ORG: &str = "6f1c0a3e-0000-4000-8000-000000000001";
const PROJECT: &str = "6f1c0a3e-0000-4000-8000-0000000000aa";

const BUILD: &str = "image: cimg/base:current\ninputs: \"src/**/*\"\nsteps:\n  - run:\n      name: Build\n      command: sh src/build.sh\n";
/// Two containers; the one `src/fail` names fails.
const SPLIT: &str = "image: cimg/base:current\ncircleci:\n  parallelism: 2\ninputs: \"src/**/*\"\nsteps:\n  - run:\n      name: Split\n      command: '[ \"$CIRCLE_NODE_INDEX\" != \"$(cat src/fail)\" ]'\n";

fn fixture(store: &PassStore) -> FixtureRepo {
    fixture_with(store, "", "", &[])
}

/// The fixture with `build_step` and `split_step` (shell, run after each job's own step) added,
/// and `scripts` (path, contents) written before it generates.
fn fixture_with(
    store: &PassStore,
    build_step: &str,
    split_step: &str,
    scripts: &[(&str, &str)],
) -> FixtureRepo {
    let extra = |step: &str| {
        if step.is_empty() {
            String::new()
        } else {
            format!("  - run:\n      name: Extra\n      command: '{step}'\n")
        }
    };
    let repo = FixtureRepo::new();
    for (path, contents) in scripts {
        repo.write(path, contents);
    }
    repo.write(
        ".cigen/config.yml",
        &format!("provider: circleci\npass_store:\n  url: {}\n", store.url()),
    )
    .write(
        ".cigen/workflows/ci/jobs/build.yml",
        &format!("{BUILD}{}", extra(build_step)),
    )
    .write(
        ".cigen/workflows/ci/jobs/split.yml",
        &format!("{SPLIT}{}", extra(split_step)),
    )
    .write("src/build.sh", "echo building\n")
    .write("src/fail", "none\n")
    .generate();
    let name = repo.path().file_name().unwrap().to_string_lossy();
    store.add_circleci_project(ORG, PROJECT, &format!("github.com/mockci/{name}"));
    store.set_circleci_default_branch(PROJECT, "main");
    repo
}

fn simulator(repo: &FixtureRepo, store: &PassStore) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .circleci_ids(ORG, PROJECT)
        .oidc_provider(store.oidc());
    sim
}

fn setup() -> (PassStore, FixtureRepo, Simulator) {
    let store = PassStore::start().unwrap();
    let repo = fixture(&store);
    let sim = simulator(&repo, &store);
    (store, repo, sim)
}

fn push(branch: &str, sha: &str) -> Event {
    Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    }
}

/// Runs the pipeline, checks the setup job and the gate passed, and says which jobs ran.
fn ran(sim: &mut Simulator, event: &Event) -> (bool, bool) {
    let report: PipelineReport = sim.run_circleci(event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    (report.ran("build"), report.ran("split"))
}

/// The passes the store holds, as `(job, scope)`, oldest first.
fn passes(store: &PassStore) -> Vec<(String, Scope)> {
    let mut passes = store.passes();
    passes.sort_by_key(|pass| pass.recorded_at);
    passes
        .into_iter()
        .map(|pass| (pass.job, pass.scope))
        .collect()
}

fn trusted(jobs: &[&str]) -> Vec<(String, Scope)> {
    jobs.iter()
        .map(|job| (job.to_string(), Scope::Trusted))
        .collect()
}

#[test]
fn main_records_its_passes_and_its_next_pipeline_skips_until_an_input_changes() {
    let (store, repo, mut sim) = setup();
    let first = repo.commit("initial");
    assert_eq!(ran(&mut sim, &push("main", &first)), (true, true));
    assert_eq!(passes(&store), trusted(&["build", "split"]));

    assert_eq!(ran(&mut sim, &push("main", &first)), (false, false));

    repo.write("src/build.sh", "echo building more\n");
    let changed = repo.commit("change an input");
    assert_eq!(
        ran(&mut sim, &push("main", &changed)),
        (true, true),
        "a changed input must run its jobs"
    );
    assert_eq!(passes(&store).len(), 4, "{:?}", passes(&store));
    assert_eq!(ran(&mut sim, &push("main", &changed)), (false, false));
}

#[test]
fn a_branch_skips_on_mains_passes_but_its_own_never_count_on_main() {
    let (store, repo, mut sim) = setup();
    let first = repo.commit("initial");
    ran(&mut sim, &push("main", &first));
    assert_eq!(ran(&mut sim, &push("feature", &first)), (false, false));

    repo.write("src/build.sh", "echo building on the branch\n");
    let branch = repo.commit("change on the branch");
    assert_eq!(ran(&mut sim, &push("feature", &branch)), (true, true));
    let feature = Scope::Ref("refs/heads/feature".into());
    assert_eq!(
        passes(&store)[2..],
        [
            ("build".to_string(), feature.clone()),
            ("split".to_string(), feature)
        ]
    );
    assert_eq!(
        ran(&mut sim, &push("feature", &branch)),
        (false, false),
        "the branch reads its own passes"
    );
    assert_eq!(
        ran(&mut sim, &push("main", &branch)),
        (true, true),
        "main never reads a branch's passes"
    );
}

#[test]
fn every_way_the_store_fails_runs_every_job() {
    let (store, repo, mut sim) = setup();
    let sha = repo.commit("initial");
    ran(&mut sim, &push("main", &sha));
    for mode in [
        Mode::Down,
        Mode::Slow(Duration::from_secs(3)),
        Mode::Garbage,
        Mode::WrongKey,
        Mode::Error,
    ] {
        store.set_mode(mode);
        assert_eq!(ran(&mut sim, &push("main", &sha)), (true, true), "{mode:?}");
    }
    store.set_mode(Mode::Normal);
    assert_eq!(ran(&mut sim, &push("main", &sha)), (false, false));
}

#[test]
fn a_refused_token_or_none_runs_every_job_and_records_nothing() {
    let (store, repo, _) = setup();
    let sha = repo.commit("initial");
    // A project the store doesn't serve: every call is a 403.
    let mut other = simulator(&repo, &store);
    other.circleci_ids(ORG, "6f1c0a3e-0000-4000-8000-0000000000bb");
    assert_eq!(ran(&mut other, &push("main", &sha)), (true, true));
    assert_eq!(ran(&mut other, &push("main", &sha)), (true, true));
    // No token at all.
    let mut tokenless = Simulator::new(repo.path()).unwrap();
    tokenless
        .runner_env("CIGEN_RELEASE_URL", &support::release::release_url())
        .runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .circleci_ids(ORG, PROJECT);
    assert_eq!(ran(&mut tokenless, &push("main", &sha)), (true, true));
    assert!(passes(&store).is_empty(), "{:?}", passes(&store));
}

#[test]
fn a_fork_build_runs_every_job_and_records_nothing() {
    let (store, repo, mut sim) = setup();
    let sha = repo.commit("initial");
    ran(&mut sim, &push("main", &sha));
    sim.fork_pull_requests(true);
    let fork = Event::PullRequest {
        number: 1,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.clone(),
    };
    assert_eq!(ran(&mut sim, &fork), (true, true));
    assert_eq!(passes(&store), trusted(&["build", "split"]));
}

#[test]
fn a_job_with_parallelism_records_only_when_every_container_passed() {
    let (store, repo, mut sim) = setup();
    repo.write("src/fail", "1\n");
    let failing = repo.commit("container 1 fails");
    let report = sim.run_circleci(&push("main", &failing)).unwrap();
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
    assert_eq!(passes(&store), trusted(&["build"]));
    let report = sim.run_circleci(&push("main", &failing)).unwrap();
    assert!(
        report.ran("split") && !report.ran("build"),
        "split has no pass: {report}"
    );
}

#[test]
fn circleci_takes_an_http_store_but_not_a_bucket_yet() {
    let generate = |top: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            "cigen.yml",
            &format!(
                "provider: circleci\n{top}workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          - run: make\n"
            ),
        );
        support::cigen()
            .current_dir(repo.path())
            .args(["generate"])
            .output()
            .unwrap()
    };
    let http = generate("pass_store:\n  url: https://store.example.com/cigen\n");
    assert!(http.status.success(), "{http:?}");
    let s3 = generate("pass_store:\n  s3:\n    bucket: passes\n    region: us-east-1\n");
    assert!(!s3.status.success(), "{s3:?}");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&s3.stdout),
        String::from_utf8_lossy(&s3.stderr)
    );
    assert!(text.contains("doesn't work on CircleCI yet"), "{text}");
}

#[test]
fn a_job_whose_token_doesnt_say_no_ssh_rerun_records_nothing() {
    // The gate's own token says `false`, so only the job's own check keeps its pass out.
    for claim in [
        Some(serde_json::Value::Bool(true)),
        None,
        Some(serde_json::Value::String("false".into())),
    ] {
        let (store, repo, mut sim) = setup();
        let sha = repo.commit("initial");
        sim.circleci_ssh_rerun("split", claim.clone());
        assert_eq!(
            ran(&mut sim, &push("main", &sha)),
            (true, true),
            "{claim:?}"
        );
        assert_eq!(passes(&store), trusted(&["build"]), "{claim:?}");
        assert_eq!(
            ran(&mut sim, &push("main", &sha)),
            (false, true),
            "{claim:?}"
        );
    }
}

#[test]
fn a_hash_file_that_isnt_one_hash_records_nothing() {
    // `build` tries to record `split` for it, and `split`'s container 1 fails.
    let store = PassStore::start().unwrap();
    // The strict reader refuses it inline.
    let repo = fixture_with(
        &store,
        "sh tools/record.sh",
        "",
        &[(
            "tools/record.sh",
            r#"printf " --job split=%064d" 0 >> "${MOCKCI_TMP:-/tmp}/cigen/hashes/build""#,
        )],
    );
    repo.write("src/fail", "1\n");
    let mut sim = simulator(&repo, &store);
    let sha = repo.commit("initial");
    let report = sim.run_circleci(&push("main", &sha)).unwrap();
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
    assert!(passes(&store).is_empty(), "{:?}", passes(&store));
}

#[test]
fn containers_that_hashed_differently_record_nothing() {
    let store = PassStore::start().unwrap();
    // A script, since the strict reader refuses this write as a step's own.
    let repo = fixture_with(
        &store,
        "",
        "sh tools/tamper.sh",
        &[(
            "tools/tamper.sh",
            r#"[ "$CIRCLE_NODE_INDEX" != 1 ] || printf %064d 1 > "${MOCKCI_TMP:-/tmp}/cigen/hashes/split""#,
        )],
    );
    let mut sim = simulator(&repo, &store);
    let sha = repo.commit("initial");
    assert_eq!(ran(&mut sim, &push("main", &sha)), (true, true));
    assert_eq!(passes(&store), trusted(&["build"]));
}
