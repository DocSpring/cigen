//! Order-only needs (`after:`) on CircleCI, end to end in mockci: the setup job's plan continues
//! without a passed job in a running job's `after`, a change to that job still runs both, and a
//! failure in it still fails the gate.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
         shard:\n        image: cimg/base:current\n        matrix:\n          n: ['1', '2']\n        \
         inputs: ['tests/**']\n        steps:\n          \
         - run: { name: Unit tests, command: 'sh tests/shard.sh ${{ matrix.n }}' }\n      \
         e2e:\n        image: cimg/base:current\n        inputs: ['e2e/**']\n        steps:\n          \
         - run: { name: E2E, command: sh e2e/e2e.sh }\n      \
         build:\n        image: cimg/base:current\n        needs: [e2e]\n        after: [shard]\n        \
         inputs: ['frontend/**']\n        steps:\n          \
         - run: { name: Build, command: 'echo \"shards saw $(cat tests/value)\"' }\n",
    )
    .write("tests/shard.sh", "echo \"shard $1 tests $(cat tests/value)\"\n")
    .write("tests/value", "one\n")
    .write("e2e/e2e.sh", "echo e2e\n")
    .write("frontend/app.js", "1\n")
    .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

fn pipeline(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let report = sim.run_circleci(&push(sha)).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

fn ran(report: &PipelineReport) -> Vec<&'static str> {
    ["shard-1", "shard-2", "e2e", "build"]
        .into_iter()
        .filter(|job| report.ran(job))
        .collect()
}

fn green(report: &PipelineReport) {
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
}

fn started() -> (FixtureRepo, Simulator) {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let report = pipeline(&mut sim, &repo.commit("initial"));
    green(&report);
    assert_eq!(
        ran(&report),
        ["shard-1", "shard-2", "e2e", "build"],
        "{report}"
    );
    (repo, sim)
}

#[test]
fn a_job_that_runs_continues_without_the_passed_jobs_in_its_after() {
    let (repo, mut sim) = started();
    repo.write("e2e/e2e.sh", "echo e2e again\n");
    let report = pipeline(&mut sim, &repo.commit("change e2e"));
    green(&report);
    assert_eq!(ran(&report), ["e2e", "build"], "{report}");
}

#[test]
fn a_change_to_a_shard_still_runs_the_build_with_it() {
    let (repo, mut sim) = started();
    repo.write("tests/value", "two\n");
    let report = pipeline(&mut sim, &repo.commit("change the shards"));
    green(&report);
    assert_eq!(
        ran(&report),
        ["shard-1", "shard-2", "e2e", "build"],
        "{report}"
    );
    let build = report.job("build");
    assert!(
        build
            .steps
            .iter()
            .any(|step| step.log.contains("shards saw two")),
        "{report}"
    );
}

#[test]
fn a_failing_shard_fails_the_gate_and_holds_the_build() {
    let (repo, mut sim) = started();
    repo.write("tests/value", "two\n")
        .write("tests/shard.sh", "[ \"$1\" = 2 ] && exit 1; echo ok\n");
    let report = pipeline(&mut sim, &repo.commit("break a shard"));
    assert_eq!(report.job("shard-2").result, Outcome::Failure, "{report}");
    assert!(!report.ran("build"), "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}

/// `.circleci/graph.yml` bound to the plan that reads it: a commit that skipped the hook can
/// leave a graph that isn't the config's, and an old graph could hold back a need whose outputs
/// a job now restores. A graph with one edge edited, or none, fails the plan, so every job runs.
#[test]
fn a_graph_that_isnt_the_configs_runs_every_job() {
    for change in ["edit an edge", "delete the graph"] {
        let (repo, mut sim) = started();
        let path = repo.path().join(".circleci/graph.yml");
        let graph = std::fs::read_to_string(&path).unwrap();
        let setup = std::fs::read_to_string(repo.path().join(".circleci/config.yml")).unwrap();
        assert!(
            setup.contains(" --graph .circleci/graph.yml --graph-sha256 "),
            "{setup}"
        );
        if change == "edit an edge" {
            let start = graph.find("\n- ").expect("an edge") + 3;
            let end = start + graph[start..].find('\n').unwrap();
            assert!(graph[start..end].starts_with("build="), "{graph}");
            std::fs::write(
                &path,
                format!("{}build=e2e{}", &graph[..start], &graph[end..]),
            )
            .unwrap();
        } else {
            std::fs::remove_file(&path).unwrap();
        }
        let report = pipeline(&mut sim, &repo.commit(change));
        green(&report);
        assert_eq!(
            ran(&report),
            ["shard-1", "shard-2", "e2e", "build"],
            "{change}: {report}"
        );
        let said = format!("{report}");
        assert!(said.contains("cigen plan failed"), "{change}: {said}");
    }
}
