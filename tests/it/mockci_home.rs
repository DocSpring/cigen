//! mockci gives each job its own empty `HOME`, as a hosted runner does, and caches paths
//! under `~/` there.

use crate::support;

use cigen_mockci::{Event, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const CACHE: &str = "actions/cache@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

#[test]
fn each_job_has_its_own_home_and_caches_paths_under_it() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        &format!(
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: {CACHE}\n        with:\n          path: ~/.cache/tool\n          key: tool-v1\n      - name: Use the cache\n        run: |\n          test \"$HOME\" != \"$HOST_HOME\"\n          if [ -f ~/.cache/tool/built ]; then echo restored; else echo empty; fi\n          mkdir -p ~/.cache/tool\n          echo yes > ~/.cache/tool/built\n"
        ),
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.runner_env("HOST_HOME", &std::env::var("HOME").unwrap());

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let log = &first.job("test").step("Use the cache").log;
    assert!(log.contains("empty"), "{first}");

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let log = &second.job("test").step("Use the cache").log;
    assert!(log.contains("restored"), "{second}");
}

#[test]
fn a_home_path_cannot_reach_outside_home() {
    for path in ["~//etc/hosts", "~/../outside", "~/a/../../outside", "~/"] {
        let repo = FixtureRepo::new();
        repo.write(
            WORKFLOW,
            &format!(
                "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: {CACHE}\n        with:\n          path: {path}\n          key: tool-v1\n"
            ),
        );
        let sha = repo.commit("initial");
        let mut sim = Simulator::new(repo.path()).unwrap();
        let error = format!("{:#}", sim.run(WORKFLOW, &push(&sha)).unwrap_err());
        assert!(
            error.contains("mockci only caches paths inside the workspace or under `~/`"),
            "{path}: {error}"
        );
    }
}

#[test]
fn a_rerun_attempt_starts_with_an_empty_home() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - name: Mark\n        run: |\n          if [ -e ~/marker ]; then echo \"home kept: $(cat ~/marker)\"; else echo empty home; fi\n          echo \"$GITHUB_RUN_ATTEMPT\" > ~/marker\n          exit 1\n",
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        first.job("test").step("Mark").log.contains("empty home"),
        "{first}"
    );
    let second = sim.rerun_failed(&first).unwrap();
    let log = &second.job("test").step("Mark").log;
    assert!(
        log.contains("empty home"),
        "a re-run gets a fresh runner, so attempt 1's HOME is gone\n{second}"
    );
}
