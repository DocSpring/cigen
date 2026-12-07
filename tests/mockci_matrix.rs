//! GitHub's own matrix in mockci: each entry a job of its own, from axes, `include` and
//! `exclude` or from another job's output, and the job as its dependents see it. Each case
//! follows a run in the private probe repository cigen-dev/matrix-skip-probe (MOCK_CI.md).

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

fn run(workflow: &str) -> RunReport {
    let repo = FixtureRepo::new();
    repo.write(WORKFLOW, workflow);
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.run(
        WORKFLOW,
        &Event::Push {
            branch: "main".into(),
            sha,
        },
    )
    .unwrap()
}

/// The last step's log of `entry`.
fn printed(run: &RunReport, job: &str, entry: &str) -> String {
    let entry = run.job(job).entry(entry);
    entry.steps.last().unwrap().log.trim().to_string()
}

#[test]
fn a_written_matrix_runs_each_entry_with_its_values() {
    let run = run(r#"on: push
jobs:
  test:
    runs-on: ${{ matrix.os }}
    strategy:
      matrix:
        os: [ubuntu-latest, macos-latest]
        node: [20, 22]
        exclude:
          - { os: macos-latest, node: 20 }
        include:
          - { node: 22, extra: yes }
    steps:
      - run: echo "${{ runner.os }} ${{ matrix.node }} ${{ matrix.extra }}"
"#);
    let test = run.job("test");
    assert_eq!(test.result, Outcome::Success, "{run}");
    let names: Vec<&str> = test
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "test (ubuntu-latest, 20)",
            "test (ubuntu-latest, 22, yes)",
            "test (macos-latest, 22, yes)"
        ]
    );
    assert_eq!(
        printed(&run, "test", "test (ubuntu-latest, 20)"),
        "Linux 20"
    );
    assert_eq!(
        printed(&run, "test", "test (macos-latest, 22, yes)"),
        "macOS 22 yes"
    );
}

/// A generator job's output, through `fromJson`: three entries, and a dependent sees success and
/// the outputs the entries set.
#[test]
fn a_matrix_from_another_jobs_output() {
    let run = run(r#"on: push
jobs:
  gen:
    runs-on: ubuntu-latest
    outputs:
      matrix: ${{ steps.m.outputs.matrix }}
    steps:
      - id: m
        run: echo 'matrix={"shard":["a","b","c"]}' >> "$GITHUB_OUTPUT"
  tests:
    needs: gen
    runs-on: ubuntu-latest
    strategy:
      matrix: ${{ fromJson(needs.gen.outputs.matrix) }}
    outputs:
      seen: ${{ steps.o.outputs.seen }}
    steps:
      - id: o
        run: echo "seen=yes" >> "$GITHUB_OUTPUT"
      - run: echo "shard ${{ matrix.shard }}"
  after:
    needs: tests
    runs-on: ubuntu-latest
    steps:
      - run: echo "${{ needs.tests.result }} ${{ needs.tests.outputs.seen }}"
"#);
    for shard in ["a", "b", "c"] {
        let name = format!("tests ({shard})");
        assert_eq!(printed(&run, "tests", &name), format!("shard {shard}"));
    }
    let after = run.job("after");
    assert_eq!(after.steps[0].log.trim(), "success yes", "{run}");
}

/// The probe's planner-like jobs: `plan` decides whether `gen` and `tests` run.
fn planned(generator: &str, tests: &str, matrix: &str) -> String {
    format!(
        r#"on: push
jobs:
  plan:
    runs-on: ubuntu-latest
    outputs:
      gen: ${{{{ steps.p.outputs.gen }}}}
      tests: ${{{{ steps.p.outputs.tests }}}}
    steps:
      - id: p
        run: |
          echo "gen={generator}" >> "$GITHUB_OUTPUT"
          echo "tests={tests}" >> "$GITHUB_OUTPUT"
  gen:
    needs: plan
    if: needs.plan.outputs.gen == 'run'
    runs-on: ubuntu-latest
    outputs:
      matrix: ${{{{ steps.m.outputs.matrix }}}}
    steps:
      - id: m
        run: echo 'matrix={matrix}' >> "$GITHUB_OUTPUT"
  tests:
    needs: [plan, gen]
    if: always() && needs.plan.outputs.tests == 'run'
    runs-on: ubuntu-latest
    strategy:
      matrix: ${{{{ fromJson(needs.gen.outputs.matrix) }}}}
    steps:
      - run: echo "shard ${{{{ matrix.shard }}}}"
  after:
    needs: [plan, tests]
    if: always()
    runs-on: ubuntu-latest
    steps:
      - run: echo "tests result=${{{{ needs.tests.result }}}}"
"#
    )
}

const SHARDS: &str = r#"{"shard":["a","b","c"]}"#;

/// GitHub reads a job's `if` before its `strategy`: skipped with its generator, the job skips,
/// though `fromJson('')` would fail (probe run 47848620621).
#[test]
fn a_job_whose_if_is_false_skips_without_reading_its_matrix() {
    let run = run(&planned("skip", "skip", SHARDS));
    assert_eq!(run.job("tests").result, Outcome::Skipped, "{run}");
    assert!(run.job("tests").entries.is_empty());
    assert_eq!(run.conclusion, Outcome::Success, "{run}");
    assert_eq!(run.job("after").steps[0].log.trim(), "tests result=skipped");
}

/// Running without its generator, the job gets no entries and fails (probe run 47848620773);
/// so does an empty matrix (probe run 47849113038).
#[test]
fn a_matrix_that_cant_be_read_or_is_empty_fails_the_job_without_entries() {
    for (generator, matrix) in [("skip", SHARDS), ("run", r#"{"shard":[]}"#)] {
        let run = run(&planned(generator, "run", matrix));
        let tests = run.job("tests");
        assert_eq!(tests.result, Outcome::Failure, "{generator}: {run}");
        assert!(tests.entries.is_empty(), "{generator}: {run}");
        let error = tests.error.as_deref().unwrap_or_default();
        assert!(
            error.starts_with("strategy could not be evaluated"),
            "{error}"
        );
        assert_eq!(run.conclusion, Outcome::Failure, "{generator}: {run}");
        assert_eq!(run.job("after").steps[0].log.trim(), "tests result=failure");
    }
}

fn fail_fast(setting: &str) -> RunReport {
    run(&format!(
        r#"on: push
jobs:
  tests:
    runs-on: ubuntu-latest
    strategy:
      {setting}
      matrix:
        shard: [a, b, c]
    steps:
      - run: test "${{{{ matrix.shard }}}}" != b
"#
    ))
}

/// One entry failing cancels the entries not yet finished (probe run 47849113096). mockci runs
/// entries in order, so `a` finishes first.
#[test]
fn fail_fast_cancels_the_entries_after_a_failure() {
    let run = fail_fast("fail-fast: true");
    let tests = run.job("tests");
    assert_eq!(tests.result, Outcome::Failure, "{run}");
    let results: Vec<Outcome> = tests.entries.iter().map(|entry| entry.result).collect();
    assert_eq!(
        results,
        [Outcome::Success, Outcome::Failure, Outcome::Cancelled]
    );

    let run = fail_fast("fail-fast: false");
    let results: Vec<Outcome> = (run.job("tests").entries.iter())
        .map(|entry| entry.result)
        .collect();
    assert_eq!(
        results,
        [Outcome::Success, Outcome::Failure, Outcome::Success]
    );
}

/// GitHub re-runs only a matrix's failed entries, which mockci doesn't model.
#[test]
fn rerunning_a_failed_matrix_job_is_refused() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        "on: push\njobs:\n  tests:\n    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        \
         shard: [a, b]\n    steps:\n      - run: test \"${{ matrix.shard }}\" != b\n",
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let event = Event::Push {
        branch: "main".into(),
        sha,
    };
    let run = sim.run(WORKFLOW, &event).unwrap();
    let error = format!("{:#}", sim.rerun_failed(&run).unwrap_err());
    assert!(error.contains("matrix"), "{error}");
}
