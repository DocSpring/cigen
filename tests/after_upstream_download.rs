//! Known problem 48: a downloader that reaches the job it downloads from only through another
//! job's `after:` runs while the plan skips that job, and its download finds nothing.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

/// `build` uploads `dist`; `lint` has `build` in its `after`; `report` needs `lint` and
/// downloads `dist` with `continue-on-error`, so it succeeds without it.
fn config(skip: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    skip: {skip}\n    jobs:\n      \
         build:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: {{ name: Build, command: 'mkdir -p out && cp src/b.sh out/bin' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: dist, path: out }}\n      \
         lint:\n        image: rust:latest\n        inputs: ['lint/**']\n        after: [build]\n        \
         steps:\n          - run: {{ name: Lint, command: cat lint/x }}\n      \
         report:\n        image: rust:latest\n        inputs: ['report/**']\n        needs: [lint]\n        \
         steps:\n          - uses: actions/download-artifact@v4\n            with: {{ name: dist, path: got }}\n            continue-on-error: true\n          \
         - run: {{ name: Report, command: sh report/r.sh }}\n"
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/b.sh", "echo built\n")
        .write("lint/x", "lint\n")
        .write("report/r.sh", "cat got/bin || echo no artifact\n");
    repo
}

fn run(sim: &mut cigen_mockci::Simulator, sha: &str) -> RunReport {
    let report = sim.run(WORKFLOW, &push(sha)).expect("run the workflow");
    assert!(report.triggered, "{report}");
    assert_ne!(report.job("report").result, Outcome::Failure, "{report}");
    report
}

/// Under the planner, only `report`'s input changes: the plan runs `build` with it, though
/// `report` reaches `build` only across `lint`'s `after`, so its download finds `dist`. Before,
/// the plan skipped `build`, and `report` passed on nothing.
#[test]
fn the_planner_runs_a_job_downloaded_from_across_an_after() {
    let repo = repo(&config("planner"));
    repo.generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = run(&mut sim, &sha);
    assert!(
        first.job("report").step("Report").log.contains("built"),
        "{first}"
    );
    let again = run(&mut sim, &sha);
    assert_eq!(again.job("report").result, Outcome::Skipped, "{again}");

    repo.write(
        "report/r.sh",
        "cat got/bin || echo no artifact; echo again\n",
    );
    let sha = repo.commit("change the report");
    let changed = run(&mut sim, &sha);
    assert_eq!(
        changed.job("cigen_gate").result,
        Outcome::Success,
        "{changed}"
    );
    assert!(changed.job("build").ran("Build"), "{changed}");
    let log = &changed.job("report").step("Report").log;
    assert!(
        log.contains("built") && !log.contains("no artifact"),
        "{changed}"
    );
}

/// Checking its pass in the job, `report` can't make `build` run: `build` finds its pass and
/// uploads nothing, `report` passes on nothing and records nothing (#279, known problem 51), so
/// the same commit runs it again.
#[test]
fn in_the_job_a_download_across_an_after_records_nothing() {
    let repo = repo(&config("in_job"));
    repo.generate();
    let mut sim = simulator(&repo);
    run(&mut sim, &repo.commit("initial"));
    repo.write(
        "report/r.sh",
        "cat got/bin || echo no artifact; echo again\n",
    );
    let sha = repo.commit("change the report");
    let changed = run(&mut sim, &sha);
    assert!(!changed.job("build").ran("Build"), "{changed}");
    assert!(
        changed
            .job("report")
            .step("Report")
            .log
            .contains("no artifact"),
        "{changed}"
    );
    let again = run(&mut sim, &sha);
    assert!(again.job("report").ran("Report"), "{again}");
}
