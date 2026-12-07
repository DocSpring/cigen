//! Issue #273: under `skip: planner`, a planned downloader whose producer skips its own steps in
//! the job (`skip: in_job`) can run on nothing: the producer finds its pass, skips its steps and
//! uploads nothing, and a `continue-on-error` download lets the downloader succeed. The gate must
//! never record such a downloader, so the next push runs it again.

use crate::support;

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

/// When its producer ran its steps and uploaded, the planned downloader records (#280), and a
/// change to the producer's input runs both again.
#[test]
fn a_downloader_whose_producer_ran_records_and_reruns_with_it() {
    for (repo, mut sim, _store) in both() {
        let sha = repo.commit("initial");
        let first = run(&mut sim, &push(&sha));
        assert!(
            first.job("report").step("Report").log.contains("building"),
            "{first}"
        );
        let again = run(&mut sim, &push(&sha));
        assert!(!reported(&again), "{again}");

        repo.write("src/build.sh", "echo building again\n");
        let sha = repo.commit("change the build");
        let changed = run(&mut sim, &push(&sha));
        assert!(changed.job("build").ran("Build"), "{changed}");
        assert!(
            changed
                .job("report")
                .step("Report")
                .log
                .contains("building again"),
            "{changed}"
        );
    }
}

/// A GitHub matrix producer can't say it ran: the gate writes no step that records the
/// downloader.
#[test]
fn behind_a_github_matrix_producer_the_gate_has_no_record_step() {
    let config = config("").replacen(
        "        inputs: ['src/**']\n",
        "        inputs: ['src/**']\n        github:\n          strategy:\n            matrix:\n              rust: [stable, beta]\n",
        1,
    );
    let repo = repo_with(&config);
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    let names: Vec<&str> = workflow["jobs"]["cigen_gate"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter_map(|step| step["name"].as_str())
        .collect();
    assert!(
        !names.contains(&"Record report") && !names.contains(&"Save report"),
        "{names:?}"
    );
}

/// A plain download (no `continue-on-error`): an unchanged push skips both jobs, and so does an
/// unrelated commit. Before #280 the planned downloader never recorded, so it ran again while
/// its producer skipped, and its download failed.
#[test]
fn a_plain_download_skips_with_its_producer() {
    for (repo, mut sim, _store) in both() {
        let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
        repo.write(
            ".cigen/config.yml",
            &config.replace("            continue-on-error: true\n", ""),
        )
        .generate();
        let sha = repo.commit("initial");
        run(&mut sim, &push(&sha));
        let again = run(&mut sim, &push(&sha));
        assert!(!reported(&again), "{again}");
        repo.write("README.md", "unrelated\n");
        let sha = repo.commit("unrelated");
        let unrelated = run(&mut sim, &push(&sha));
        assert!(!reported(&unrelated), "{unrelated}");
    }
}
