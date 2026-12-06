//! mockci's run attempts and `lookup-only` cache restores, the groundwork for the planner job:
//! "re-run all jobs" and "re-run failed jobs" make the next attempt of a run, and a planner
//! looks passes up without downloading them.

use crate::support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

fn simulate(workflow: &str) -> (FixtureRepo, Simulator, Event) {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, workflow);
    let sha = repo.commit("initial");
    let sim = Simulator::new(repo.path()).unwrap();
    let event = Event::Push {
        branch: "main".into(),
        sha,
    };
    (repo, sim, event)
}

fn log(run: &RunReport, job: &str) -> String {
    run.job(job)
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

const LOOKUP: &str = r#"on: push
jobs:
  save:
    runs-on: ubuntu-latest
    steps:
      - run: mkdir -p stored && echo cached > stored/file
      - uses: actions/cache/save@v4
        with: { path: stored, key: pass-abc }
  look:
    needs: save
    runs-on: ubuntu-latest
    steps:
      - id: exact
        uses: actions/cache/restore@v4
        with: { path: stored, key: pass-abc, lookup-only: true }
      - id: partial
        uses: actions/cache/restore@v4
        with: { path: stored, key: pass-xyz, restore-keys: pass-, lookup-only: true }
      - id: miss
        uses: actions/cache/restore@v4
        with: { path: stored, key: other, lookup-only: true }
      - run: |
          echo "exact=${{ steps.exact.outputs.cache-hit }} ${{ steps.exact.outputs.cache-matched-key }}"
          echo "partial=${{ steps.partial.outputs.cache-hit }} ${{ steps.partial.outputs.cache-matched-key }}"
          echo "miss=[${{ steps.miss.outputs.cache-hit }}]"
          test ! -e stored && echo "nothing downloaded"
"#;

#[test]
fn lookup_only_reports_the_match_without_downloading() {
    let (_repo, mut sim, event) = simulate(LOOKUP);
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(run.job("look").result, Outcome::Success, "{run}");
    let log = log(&run, "look");
    assert!(log.contains("exact=true pass-abc"), "{run}");
    assert!(log.contains("partial=false pass-abc"), "{run}");
    assert!(log.contains("miss=[]"), "{run}");
    assert!(log.contains("nothing downloaded"), "{run}");
    assert!(
        log.contains("Cache found and can be restored from key: pass-abc"),
        "{run}"
    );
    let actions: Vec<(&str, &str)> = run
        .job("look")
        .cache_events
        .iter()
        .map(|event| (event.action.as_str(), event.result.as_str()))
        .collect();
    assert_eq!(
        actions,
        [("lookup", "hit"), ("lookup", "partial"), ("lookup", "miss")],
        "{run}"
    );
}

/// `flaky` fails on the first attempt only. `build` records the attempt it ran in as an output
/// and uploads an artifact; `after` needs both and reads them.
const FLAKY: &str = r#"on: push
jobs:
  build:
    runs-on: ubuntu-latest
    outputs:
      ran_in: ${{ steps.mark.outputs.ran_in }}
    steps:
      - id: mark
        run: |
          echo "ran_in=${{ github.run_attempt }}" >> "$GITHUB_OUTPUT"
          mkdir -p out && echo "built in $GITHUB_RUN_ATTEMPT" > out/bin
      - uses: actions/upload-artifact@v4
        with: { name: bin, path: out }
  flaky:
    runs-on: ubuntu-latest
    steps:
      - run: test "$GITHUB_RUN_ATTEMPT" != 1
  after:
    needs: [build, flaky]
    runs-on: ubuntu-latest
    steps:
      - uses: actions/download-artifact@v4
        with: { name: bin, path: got }
      - run: echo "build ran in ${{ needs.build.outputs.ran_in }}; $(cat got/bin)"
  forced:
    if: github.run_attempt != '1'
    runs-on: ubuntu-latest
    steps:
      - run: echo "only on a re-run"
"#;

#[test]
fn rerun_failed_runs_the_failed_jobs_and_their_dependents_and_keeps_the_rest() {
    let (_repo, mut sim, event) = simulate(FLAKY);
    let first = sim.run(WORKFLOW, &event).unwrap();
    assert_eq!(first.attempt, 1);
    assert_eq!(first.job("flaky").result, Outcome::Failure, "{first}");
    assert_eq!(first.job("after").result, Outcome::Skipped, "{first}");
    assert_eq!(first.job("forced").result, Outcome::Skipped, "{first}");

    let second = sim.rerun_failed(&first).unwrap();
    assert_eq!((second.run_id, second.attempt), (first.run_id, 2));
    assert_eq!(second.job("flaky").result, Outcome::Success, "{second}");
    // `build` wasn't run again: its output and artifact are attempt 1's.
    assert_eq!(second.job("build").outputs["ran_in"], "1", "{second}");
    assert_eq!(second.job("after").result, Outcome::Success, "{second}");
    assert!(
        log(&second, "after").contains("build ran in 1; built in 1"),
        "{second}"
    );
    // A job skipped by its own `if:`, with no failed job before it, is kept as it was.
    assert_eq!(second.job("forced").result, Outcome::Skipped, "{second}");
    assert_eq!(second.conclusion, Outcome::Success);

    let error = sim.rerun_failed(&second).unwrap_err().to_string();
    assert!(error.contains("no failed jobs"), "{error}");
}

#[test]
fn rerun_all_runs_every_job_in_the_next_attempt() {
    let (_repo, mut sim, event) = simulate(FLAKY);
    let first = sim.run(WORKFLOW, &event).unwrap();
    let second = sim.rerun_all(&first).unwrap();
    assert_eq!(second.attempt, 2);
    assert_eq!(second.job("build").outputs["ran_in"], "2", "{second}");
    // Each attempt uploads its own `bin`, and a download takes the latest.
    assert!(
        log(&second, "after").contains("build ran in 2; built in 2"),
        "{second}"
    );
    assert_eq!(second.job("forced").result, Outcome::Success, "{second}");
    let third = sim.rerun_all(&second).unwrap();
    assert_eq!(third.attempt, 3);
    assert_eq!(third.job("build").outputs["ran_in"], "3", "{third}");
}

#[test]
fn a_run_that_never_started_cant_be_rerun() {
    let (_repo, mut sim, event) = simulate(
        "on: pull_request\njobs:\n  a:\n    runs-on: ubuntu-latest\n    steps:\n      - run: 'true'\n",
    );
    let run = sim.run(WORKFLOW, &event).unwrap();
    assert!(!run.triggered);
    let error = sim.rerun_all(&run).unwrap_err().to_string();
    assert!(error.contains("never started"), "{error}");
}
