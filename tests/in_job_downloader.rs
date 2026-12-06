//! Issue #279: a downloader that checks its own pass in the job (`skip: in_job`), behind a
//! producer that does too, can run on nothing: the producer finds its pass, skips its steps and
//! uploads nothing, and a `continue-on-error` download lets the downloader succeed. It must not
//! record that pass, so the next run on the same commit does its work again.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

/// `build` uploads `bin`; `report` needs `build` and downloads `bin` with `continue-on-error`,
/// so it succeeds without it. Both check their own pass in the job: under `skip`'s default, or
/// as jobs the planner leaves out (`job_skip`).
fn config(workflow_skip: &str, job_skip: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n{workflow_skip}    jobs:\n      \
         build:\n        image: rust:latest\n{job_skip}        inputs: ['src/**']\n        steps:\n          \
         - run: {{ name: Build, command: 'mkdir -p out && cp src/build.sh out/bin' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: out }}\n      \
         report:\n        image: rust:latest\n{job_skip}        needs: [build]\n        inputs: ['report/**']\n        steps:\n          \
         - uses: actions/download-artifact@v4\n            with: {{ name: bin, path: got }}\n            continue-on-error: true\n          \
         - run: {{ name: Report, command: sh report/report.sh }}\n"
    )
}

/// The same jobs with the workflow's default skip, and as jobs a planner workflow leaves out.
const CASES: [(&str, &str); 2] = [("", ""), ("    skip: planner\n", "        skip: in_job\n")];

fn repo_with(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/build.sh", "echo building\n")
        .write("report/report.sh", "cat got/bin || echo no artifact\n")
        .generate();
    repo
}

fn run(sim: &mut Simulator, event: &Event) -> RunReport {
    let report = sim.run(WORKFLOW, event).expect("run the workflow");
    assert!(report.triggered, "{report}");
    for job in ["build", "report"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{report}");
    }
    report
}

#[test]
fn a_downloader_whose_producer_skipped_its_steps_records_nothing() {
    for (workflow_skip, job_skip) in CASES {
        let repo = repo_with(&config(workflow_skip, job_skip));
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let first = run(&mut sim, &push(&sha));
        assert!(first.job("build").ran("Build"), "{first}");
        assert!(first.job("report").ran("Report"), "{first}");

        // Only `report`'s input changes: `build` finds its pass and uploads nothing.
        repo.write(
            "report/report.sh",
            "cat got/bin || echo no artifact, again\n",
        );
        let sha = repo.commit("change the report");
        let changed = run(&mut sim, &push(&sha));
        assert!(!changed.job("build").ran("Build"), "{changed}");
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
        assert!(again.job("report").ran("Report"), "{workflow_skip}{again}");
    }
}

/// A job that downloads nothing still records, and skips on the same commit.
#[test]
fn a_job_that_downloads_nothing_still_records() {
    let plain = config("", "").replace(
        "          - uses: actions/download-artifact@v4\n            with: { name: bin, path: got }\n            continue-on-error: true\n",
        "",
    );
    let repo = repo_with(&plain);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    assert!(first.job("report").ran("Report"), "{first}");
    let again = run(&mut sim, &push(&sha));
    assert!(!again.job("report").ran("Report"), "{again}");
}

/// The `if` of `report`'s step that records its pass, as generated.
fn record_if(config: &str) -> String {
    let repo = repo_with(config);
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    let steps = workflow["jobs"]["report"]["steps"].as_sequence().unwrap();
    let record = steps
        .iter()
        .find(|step| step["name"].as_str() == Some("Record job completion"))
        .unwrap_or_else(|| panic!("no record step: {steps:?}"));
    record["if"].as_str().unwrap().to_string()
}

#[test]
fn only_a_need_that_may_skip_its_steps_in_the_job_stops_the_record() {
    assert_eq!(record_if(&config("", "")), "false");
    // A producer the planner runs whenever it runs: when the plan skips it, `report` is skipped
    // too, so it never runs on nothing.
    let planned = config("    skip: planner\n", "").replacen(
        "        needs: [build]\n",
        "        skip: in_job\n        needs: [build]\n",
        1,
    );
    assert_ne!(record_if(&planned), "false");
    // A need that runs only when something failed skips on every green run, the only kind that
    // records.
    let failure_only = config("", "").replace(
        "        image: rust:latest\n        inputs: ['src/**']\n",
        "        image: rust:latest\n        inputs: ['src/**']\n        github:\n          if: failure()\n",
    );
    assert_ne!(record_if(&failure_only), "false");
    // The job that builds cigen has no skip flow: it runs every time, so it always uploads.
    let install = config("", "").replacen(
        "provider: github\n",
        "provider: github\ncigen_install:\n  job: build\n",
        1,
    );
    assert_ne!(record_if(&install), "false");
}
