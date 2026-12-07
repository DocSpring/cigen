//! What a GitHub matrix job may read, and what mockci refuses where GitHub would: the `strategy`
//! context, `matrix` in a job's own `if`, and `continue-on-error`. Each case follows a run in the
//! private probe repository cigen-dev/matrix-skip-probe (MOCK_CI.md).

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

fn try_run(workflow: &str) -> anyhow::Result<RunReport> {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, workflow);
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path())?;
    sim.run(
        WORKFLOW,
        &Event::Push {
            branch: "main".into(),
            sha,
        },
    )
}

fn refusal(workflow: &str) -> String {
    match try_run(workflow) {
        Ok(run) => panic!("mockci ran a workflow GitHub refuses:\n{run}"),
        Err(error) => format!("{error:#}"),
    }
}

/// The last step's log of `entry`.
fn printed(run: &RunReport, job: &str, entry: &str) -> String {
    let entry = run.job(job).entry(entry);
    entry.steps.last().unwrap().log.trim().to_string()
}

/// `strategy` as GitHub filled it in, in run 47868417683: an entry's place in its matrix, and
/// `max-parallel` the number written or every entry; a job without a matrix sees one entry of
/// one. Sharding by `job-index` and `job-total` depends on it.
#[test]
fn the_strategy_context_holds_each_entrys_place() {
    let run = try_run(
        r#"on: push
jobs:
  single:
    runs-on: ubuntu-latest
    steps:
      - run: echo "${{ strategy.job-index }}/${{ strategy.job-total }} ${{ strategy.fail-fast }} ${{ strategy.max-parallel }}"
  shards:
    runs-on: ubuntu-latest
    strategy:
      matrix:
        shard: [a, b, c]
    steps:
      - run: echo "${{ strategy.job-index }}/${{ strategy.job-total }} ${{ strategy.fail-fast }} ${{ strategy.max-parallel }}"
  limited:
    runs-on: ubuntu-latest
    strategy:
      fail-fast: false
      max-parallel: 1
      matrix:
        shard: [a, b]
    steps:
      - run: echo "${{ strategy.job-index }}/${{ strategy.job-total }} ${{ strategy.fail-fast }} ${{ strategy.max-parallel }}"
"#,
    )
    .unwrap();
    let single = run
        .job("single")
        .steps
        .last()
        .unwrap()
        .log
        .trim()
        .to_string();
    assert_eq!(single, "0/1 true 1", "{run}");
    assert_eq!(printed(&run, "shards", "shards (a)"), "0/3 true 3");
    assert_eq!(printed(&run, "shards", "shards (c)"), "2/3 true 3");
    assert_eq!(printed(&run, "limited", "limited (b)"), "1/2 false 1");
}

/// GitHub's contexts table allows only `github`, `needs`, `vars` and `inputs` in a job's `if`:
/// an entry's values aren't known until the `if` has passed.
#[test]
fn matrix_in_a_jobs_if_is_refused() {
    let error = refusal(
        r#"on: push
jobs:
  tests:
    if: matrix.shard == 'a'
    runs-on: ubuntu-latest
    strategy:
      matrix:
        shard: [a, b]
    steps:
      - run: true
"#,
    );
    assert!(error.contains("reads the `matrix` context"), "{error}");
    let error = refusal(
        r#"on: push
jobs:
  tests:
    if: ${{ strategy.job-index == 0 }}
    runs-on: ubuntu-latest
    steps:
      - run: true
"#,
    );
    assert!(error.contains("reads the `strategy` context"), "{error}");
}

/// The docs' own `continue-on-error: ${{ matrix.experimental }}` is refused, and says why.
#[test]
fn an_expression_in_a_jobs_continue_on_error_is_refused() {
    let error = refusal(
        r#"on: push
jobs:
  tests:
    runs-on: ubuntu-latest
    continue-on-error: ${{ matrix.experimental }}
    strategy:
      matrix:
        experimental: [false, true]
    steps:
      - run: true
"#,
    );
    assert!(
        error.contains("`continue-on-error`") && error.contains("entries of a GitHub matrix"),
        "{error}"
    );
}

/// An entry that fails under `continue-on-error` cancels nothing and the job succeeds, as in run
/// 47868417683 (there through `${{ matrix.s == 'b' }}`, here for every entry).
#[test]
fn a_failing_entry_under_continue_on_error_leaves_the_job_successful() {
    let run = try_run(
        r#"on: push
jobs:
  tests:
    runs-on: ubuntu-latest
    continue-on-error: true
    strategy:
      matrix:
        shard: [a, b, c]
    steps:
      - run: test "${{ matrix.shard }}" != a
"#,
    )
    .unwrap();
    let tests = run.job("tests");
    assert_eq!(tests.result, Outcome::Success, "{run}");
    let ran: Vec<&str> = (tests.entries.iter())
        .filter(|entry| !entry.steps.is_empty())
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(ran, ["tests (a)", "tests (b)", "tests (c)"], "{run}");
}
