//! Issue #272: under `skip: planner`, a planned job with no `if` of its own that needs a job
//! whose `if` decides for itself (`always()`, a planned `!cancelled()` downloader) ran after a
//! job further back failed, and the gate recorded its pass, which the next push reused. GitHub's
//! implicit `success()` covers every job a job waits for, directly or not, so under
//! `skip: in_job` it would have been skipped. The planner's condition must keep that rule.

mod support;

use cigen_mockci::{Outcome, RunReport};
use cigen_passstore::{PassStore, Scope};
use support::fixture_repo::FixtureRepo;
use support::pass_store::jobs_in;
use support::skip::{WORKFLOW, push, simulator};

/// `low` uploads, then fails when `src/check.sh` does; `mid` needs it and runs under `mid_if`
/// (`mid_extra` added); `report` needs only `mid` and reads `low`'s artifact.
fn config(top: &str, mid_if: &str, mid_extra: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         low:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: {{ name: Build, command: 'mkdir -p out && cp src/build.sh out/bin' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: out }}\n          \
         - run: {{ name: Check, command: sh src/check.sh }}\n      \
         mid:\n        image: rust:latest\n        needs: [low]\n        inputs: ['mid/**']\n        \
         github:\n          if: {mid_if}\n        steps:\n{mid_extra}          \
         - run: {{ name: Mid, command: sh mid/mid.sh }}\n      \
         report:\n        image: rust:latest\n        needs: [mid]\n        inputs: ['report/**']\n        \
         steps:\n          \
         - uses: actions/download-artifact@v4\n            with: {{ name: bin, path: got/bin }}\n          \
         - run: {{ name: Report, command: sh report/report.sh }}\n"
    )
}

const DOWNLOAD: &str = "          - uses: actions/download-artifact@v4\n            with: { name: bin, path: mid/got }\n";

fn repo_with(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/build.sh", "echo building\n")
        .write("src/check.sh", "echo broken; exit 1\n")
        .write("mid/mid.sh", "echo mid\n")
        .write("report/report.sh", "cat got/bin/bin\n")
        .generate();
    repo
}

fn run(sim: &mut cigen_mockci::Simulator, sha: &str) -> RunReport {
    let report = sim.run(WORKFLOW, &push(sha)).expect("run the workflow");
    assert!(report.triggered, "{report}");
    report
}

/// `mid` left out with `always()`, and `mid` a planned `!cancelled()` downloader.
const MIDS: [(&str, &str); 2] = [("always()", ""), ("'!cancelled()'", DOWNLOAD)];

#[test]
fn a_job_behind_a_deciding_need_skips_when_a_job_further_back_failed() {
    for (mid_if, mid_extra) in MIDS {
        let repo = repo_with(&config("", mid_if, mid_extra));
        let mut sim = simulator(&repo);
        let sha = repo.commit("a failing low");
        for attempt in 1..=2 {
            let failed = run(&mut sim, &sha);
            assert_eq!(
                failed.job("low").result,
                Outcome::Failure,
                "{mid_if}: {failed}"
            );
            assert_eq!(
                failed.job("mid").result,
                Outcome::Success,
                "{mid_if}: {failed}"
            );
            assert_eq!(
                failed.job("report").result,
                Outcome::Skipped,
                "{mid_if}, run {attempt}: report ran after low failed: {failed}"
            );
            assert_eq!(
                failed.job("cigen_gate").result,
                Outcome::Failure,
                "{failed}"
            );
        }

        // Fixed, everything runs, and the next push skips all three.
        repo.write("src/check.sh", "echo fine\n");
        let sha = repo.commit("fix low");
        let fixed = run(&mut sim, &sha);
        assert_eq!(fixed.job("cigen_gate").result, Outcome::Success, "{fixed}");
        assert_eq!(fixed.job("report").result, Outcome::Success, "{fixed}");
        let again = run(&mut sim, &sha);
        assert_eq!(again.job("cigen_gate").result, Outcome::Success, "{again}");
        assert_eq!(again.job("report").result, Outcome::Skipped, "{again}");
    }
}

/// With a pass store, `report` is never recorded on the failed run.
#[test]
fn the_gate_records_nothing_for_it_after_the_failure() {
    for (mid_if, mid_extra) in MIDS {
        let store = PassStore::start().expect("start the pass store");
        store.set_default_branch(42, "main");
        let top = format!("pass_store:\n  url: {}\n", store.url());
        let repo = repo_with(&config(&top, mid_if, mid_extra));
        let mut sim = simulator(&repo);
        sim.repository_ids(42, 7);
        sim.oidc_provider(store.oidc());
        let sha = repo.commit("a failing low");
        let failed = run(&mut sim, &sha);
        assert_eq!(failed.job("low").result, Outcome::Failure, "{failed}");
        let stored = jobs_in(&store, &Scope::Trusted);
        assert!(
            !stored.contains(&"report".to_string()),
            "{mid_if}: {stored:?}"
        );
    }
}
