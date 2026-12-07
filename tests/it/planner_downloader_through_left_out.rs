//! A planned downloader that reaches the job it downloads from through a job the planner leaves
//! out: `low` (planned) uploads `bin`, `mid` (`if: always()`, left out, checks its own pass in
//! the job) uploads nothing, and `report` (planned) needs `mid` and downloads `bin`. Under #278,
//! `report` never recorded (`mid` counted as a job that might upload nothing), so the next push
//! ran it while the plan skipped `low`, and its download failed. `mid` uploads nothing, so it
//! doesn't matter to the download (#280): `report` records and skips with `low`.

use crate::support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
     low:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
     - run: { name: Build, command: 'mkdir -p out && cp src/build.sh out/bin' }\n          \
     - uses: actions/upload-artifact@v4\n            with: { name: bin, path: out }\n      \
     mid:\n        image: rust:latest\n        needs: [low]\n        inputs: ['mid/**']\n        \
     github:\n          if: always()\n        steps:\n          \
     - run: { name: Mid, command: sh mid/mid.sh }\n      \
     report:\n        image: rust:latest\n        needs: [mid]\n        inputs: ['report/**']\n        \
     steps:\n          \
     - uses: actions/download-artifact@v4\n            with: { name: bin, path: got/bin }\n          \
     - run: { name: Report, command: sh report/report.sh }\n";

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/build.sh", "echo building\n")
        .write("mid/mid.sh", "echo mid\n")
        .write("report/report.sh", "cat got/bin/bin\n")
        .generate();
    repo
}

fn green(run: &RunReport) {
    assert_eq!(run.job("cigen_gate").result, Outcome::Success, "{run}");
}

fn reported(run: &RunReport) -> bool {
    let job = run.job("report");
    job.result != Outcome::Skipped && job.ran("Report")
}

#[test]
fn a_downloader_behind_a_left_out_job_that_uploads_nothing_records() {
    let repo = repo();
    let mut sim = simulator(&repo);
    let sha = repo.commit("green");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    green(&first);
    assert!(reported(&first), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    green(&again);
    assert!(!reported(&again), "{again}");
}

/// Only `report`'s input changes: the plan runs it, and with it `low`, whose artifact it reads.
#[test]
fn a_change_to_the_downloader_alone_finds_its_artifact() {
    let repo = repo();
    let mut sim = simulator(&repo);
    let sha = repo.commit("green");
    green(&sim.run(WORKFLOW, &push(&sha)).unwrap());
    repo.write("report/report.sh", "cat got/bin/bin\necho again\n");
    let sha = repo.commit("change the report");
    let changed = sim.run(WORKFLOW, &push(&sha)).unwrap();
    green(&changed);
    assert!(
        changed
            .job("report")
            .step("Report")
            .log
            .contains("building"),
        "{changed}"
    );
}
