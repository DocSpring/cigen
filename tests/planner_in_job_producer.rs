//! Issue #273: under `skip: planner`, a planned downloader whose producer skips its own steps in
//! the job (`skip: in_job`) can run on nothing: the producer finds its pass, skips its steps and
//! uploads nothing, and a `continue-on-error` download lets the downloader succeed. The gate must
//! never record such a downloader, so the next push runs it again.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use cigen_passstore::PassStore;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

/// `build` checks its own pass in the job and uploads `bin`; `report` is planned, needs `build`,
/// and downloads `bin` with `continue-on-error`, so it succeeds without it.
fn config(top: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         build:\n        image: rust:latest\n        skip: in_job\n        inputs: ['src/**']\n        steps:\n          \
         - run: {{ name: Build, command: 'mkdir -p out && cp src/build.sh out/bin' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: out }}\n      \
         report:\n        image: rust:latest\n        needs: [build]\n        inputs: ['report/**']\n        steps:\n          \
         - uses: actions/download-artifact@v4\n            with: {{ name: bin, path: got }}\n            continue-on-error: true\n          \
         - run: {{ name: Report, command: sh report/report.sh }}\n"
    )
}

fn repo_with(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/build.sh", "echo building\n")
        .write("report/report.sh", "cat got/bin || echo no artifact\n")
        .generate();
    repo
}

/// The two ways a planner keeps passes: the Actions cache, and the reference store.
fn both() -> Vec<(FixtureRepo, Simulator, Option<PassStore>)> {
    let cache = repo_with(&config(""));
    let cache_sim = simulator(&cache);
    let store = PassStore::start().expect("start the pass store");
    store.set_default_branch(42, "main");
    let stored = repo_with(&config(&format!("pass_store:\n  url: {}\n", store.url())));
    let mut store_sim = simulator(&stored);
    store_sim.repository_ids(42, 7);
    store_sim.oidc_provider(store.oidc());
    vec![(cache, cache_sim, None), (stored, store_sim, Some(store))]
}

fn run(sim: &mut Simulator, event: &Event) -> RunReport {
    let report = sim.run(WORKFLOW, event).expect("run the workflow");
    assert!(report.triggered, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

/// Whether `report` did its work: it ran its `Report` step.
fn reported(run: &RunReport) -> bool {
    let job = run.job("report");
    job.result != Outcome::Skipped && job.ran("Report")
}

#[test]
fn a_downloader_whose_producer_skipped_in_the_job_records_nothing() {
    for (repo, mut sim, _store) in both() {
        let sha = repo.commit("initial");
        let first = run(&mut sim, &push(&sha));
        assert!(first.job("build").ran("Build"), "{first}");
        assert!(reported(&first), "{first}");

        // Only `report`'s input changes: `build` finds its pass and uploads nothing.
        repo.write(
            "report/report.sh",
            "cat got/bin || echo no artifact, again\n",
        );
        let sha = repo.commit("change the report");
        let changed = run(&mut sim, &push(&sha));
        assert!(!changed.job("build").ran("Build"), "{changed}");
        assert!(reported(&changed), "{changed}");
        assert!(
            changed
                .job("report")
                .step("Report")
                .log
                .contains("no artifact"),
            "{changed}"
        );

        // It ran on nothing, so it recorded nothing: the same commit runs it again.
        let again = run(&mut sim, &push(&sha));
        assert!(reported(&again), "{again}");
    }
}

/// A planned job that downloads nothing still records as before.
#[test]
fn a_job_that_downloads_nothing_still_records() {
    let plain = config("").replace(
        "          - uses: actions/download-artifact@v4\n            with: { name: bin, path: got }\n            continue-on-error: true\n",
        "",
    );
    let repo = repo_with(&plain);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    assert!(reported(&first), "{first}");
    let again = run(&mut sim, &push(&sha));
    assert!(!reported(&again), "{again}");
}
