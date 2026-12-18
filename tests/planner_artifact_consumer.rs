//! Issue #240: under `skip: planner`, a job whose `if` calls `always()` or `!cancelled()` (but not
//! `failure()` or a bare `cancelled()`) and that downloads artifacts is planned like any job, so the plan runs the jobs
//! it downloads from whenever it runs, and its downloads find their artifacts. It keeps its own
//! `if`, so it still runs when a producer failed, and then records no pass: it passed on a
//! broken producer's output. A `failure()` downloader stays out of the plan, with a warning.

mod support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use cigen_passstore::{PassStore, Scope};
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;
use support::pass_store::jobs_in;
use support::skip::{WORKFLOW, push, simulator};

const JOBS: [&str; 3] = ["build", "capture", "report"];
const ARTIFACT_CODE: &str = "GITHUB_ARTIFACT_FROM_SKIPPING_JOB";

/// `build` and `capture` upload; `report` needs both, downloads both, and runs under `if`.
/// `build` fails after its upload when `src/check.sh` fails.
fn config(top: &str, report_if: &str, report_extra: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         build:\n        image: rust:latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: {{ name: Build, command: 'mkdir -p out && cp src/build.sh out/bin' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: out }}\n          \
         - run: {{ name: Check, command: sh src/check.sh }}\n      \
         capture:\n        image: rust:latest\n        inputs: ['capture/**']\n        steps:\n          \
         - run: {{ name: Capture, command: 'mkdir -p shots && cp capture/shot.txt shots/' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: shots, path: shots }}\n      \
         report:\n        image: rust:latest\n        needs: [build, capture]\n{report_extra}        \
         github:\n          if: {report_if}\n        steps:\n          \
         - uses: actions/download-artifact@v4\n            with: {{ name: bin, path: got/bin }}\n          \
         - uses: actions/download-artifact@v4\n            with: {{ name: shots, path: got/shots }}\n          \
         - run: {{ name: Report, command: sh report/report.sh }}\n"
    )
}

const INPUTS: &str = "        inputs: ['report/**']\n";

fn repo_with(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/build.sh", "echo building\n")
        .write("src/check.sh", "echo checked\n")
        .write("capture/shot.txt", "shot one\n")
        .write("report/report.sh", "cat got/bin/bin got/shots/shot.txt\n")
        .generate();
    repo
}

fn generate_stderr(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/check.sh", "echo checked\n")
        .write("report/report.sh", "cat got/bin/bin got/shots/shot.txt\n");
    let output = support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn workflow(repo: &FixtureRepo) -> Value {
    serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap()).unwrap()
}

/// Which of the three jobs did their work.
fn ran(run: &RunReport) -> Vec<&'static str> {
    JOBS.into_iter()
        .filter(|job| run.job(job).result != Outcome::Skipped)
        .collect()
}

fn gate(run: &RunReport) -> Outcome {
    run.job("cigen_gate").result
}

/// The two ways a planner keeps passes: the Actions cache, and the reference store.
fn both(report_if: &str) -> Vec<(FixtureRepo, Simulator, Option<PassStore>)> {
    let cache = repo_with(&config("", report_if, INPUTS));
    let cache_sim = simulator(&cache);
    let store = PassStore::start().expect("start the pass store");
    store.set_default_branch(42, "main");
    let top = format!("pass_store:\n  url: {}\n", store.url());
    let stored = repo_with(&config(&top, report_if, INPUTS));
    let mut store_sim = simulator(&stored);
    store_sim.repository_ids(42, 7);
    store_sim.oidc_provider(store.oidc());
    vec![(cache, cache_sim, None), (stored, store_sim, Some(store))]
}

fn run(sim: &mut Simulator, event: &Event) -> RunReport {
    let report = sim.run(WORKFLOW, event).expect("run the workflow");
    assert!(report.triggered, "{report}");
    report
}

#[test]
fn a_cancelled_aware_downloader_is_planned_and_keeps_its_own_if() {
    let repo = repo_with(&config("", "'!cancelled()'", INPUTS));
    let generated = workflow(&repo);
    let text = serde_yaml::to_string(&generated).unwrap();
    let plan = support::planner_steps::plan_output(&text, "plan", "report");
    assert_eq!(
        generated["jobs"]["report"]["if"].as_str(),
        Some(
            format!("${{{{ (!cancelled()) && needs.cigen_plan.outputs.{plan} != 'skip' }}}}")
                .as_str()
        )
    );
    let needs = generated["jobs"]["report"]["needs"].as_sequence().unwrap();
    assert!(needs.contains(&Value::from("cigen_plan")), "{needs:?}");

    // The same job without a download keeps today's rule: left out, its `if` untouched.
    let plain = config("", "'!cancelled()'", INPUTS)
        .replace(
            "          - uses: actions/download-artifact@v4\n            with: { name: bin, path: got/bin }\n",
            "",
        )
        .replace(
            "          - uses: actions/download-artifact@v4\n            with: { name: shots, path: got/shots }\n",
            "",
        );
    let repo = repo_with(&plain);
    assert_eq!(
        workflow(&repo)["jobs"]["report"]["if"].as_str(),
        Some("!cancelled()")
    );
}

/// The scenario #240 reports: only `report`'s own input changes. Before, the plan skipped
/// `build` and `capture`, and `report`'s downloads found nothing.
#[test]
fn the_downloader_runs_the_jobs_it_downloads_from_and_skips_with_them() {
    for (repo, mut sim, store) in both("'!cancelled()'") {
        let sha = repo.commit("initial");
        let first = run(&mut sim, &push(&sha));
        assert_eq!(gate(&first), Outcome::Success, "{first}");
        assert_eq!(ran(&first), JOBS, "{first}");
        if let Some(store) = &store {
            assert_eq!(jobs_in(store, &Scope::Trusted), JOBS);
        }

        let again = run(&mut sim, &push(&sha));
        assert_eq!(gate(&again), Outcome::Success, "{again}");
        assert!(ran(&again).is_empty(), "{again}");

        repo.write(
            "report/report.sh",
            "cat got/bin/bin got/shots/shot.txt; echo done\n",
        );
        let changed = run(&mut sim, &push(&repo.commit("change the report")));
        assert_eq!(gate(&changed), Outcome::Success, "{changed}");
        assert_eq!(ran(&changed), JOBS, "{changed}");
        assert!(
            changed
                .job("report")
                .steps
                .iter()
                .any(|step| step.log.contains("shot one")),
            "{changed}"
        );

        // A changed producer runs the report too: its hash covers the producer's.
        repo.write("capture/shot.txt", "shot two\n");
        let captured = run(&mut sim, &push(&repo.commit("change the capture")));
        assert_eq!(gate(&captured), Outcome::Success, "{captured}");
        assert_eq!(ran(&captured), JOBS, "{captured}");
    }
}

/// A report that succeeds on a failed producer's output records nothing, so the next push with
/// the same inputs runs both again.
#[test]
fn a_downloader_that_passes_while_a_producer_failed_records_nothing() {
    for (repo, mut sim, store) in both("'!cancelled()'") {
        repo.write("src/check.sh", "echo broken; exit 1\n");
        let sha = repo.commit("a failing check");
        let failed = run(&mut sim, &push(&sha));
        assert_eq!(failed.job("build").result, Outcome::Failure, "{failed}");
        assert_eq!(failed.job("report").result, Outcome::Success, "{failed}");
        assert_eq!(gate(&failed), Outcome::Failure, "{failed}");
        if let Some(store) = &store {
            assert_eq!(jobs_in(store, &Scope::Trusted), ["capture"]);
        }

        // Neither `build` nor `report` has a pass; `report` running runs `capture` too.
        let again = run(&mut sim, &push(&sha));
        assert_eq!(ran(&again), JOBS, "{again}");
        assert_eq!(again.job("report").result, Outcome::Success, "{again}");
    }
}

/// A cancelled run: `!cancelled()` is false, so the report doesn't run, and records nothing;
/// `always()` runs it anyway, and it records nothing either.
#[test]
fn a_cancelled_producer_leaves_the_downloader_to_its_if_and_records_nothing() {
    for (report_if, report_runs) in [("'!cancelled()'", false), ("always()", true)] {
        for (repo, mut sim, store) in both(report_if) {
            let sha = repo.commit("initial");
            sim.cancel_during("build", "Check");
            let cancelled = run(&mut sim, &push(&sha));
            assert_eq!(cancelled.conclusion, Outcome::Cancelled, "{cancelled}");
            assert_eq!(gate(&cancelled), Outcome::Failure, "{cancelled}");
            let report = cancelled.job("report").result;
            assert_eq!(
                report == Outcome::Success || report == Outcome::Failure,
                report_runs,
                "{report_if}: {cancelled}"
            );
            if let Some(store) = &store {
                let stored = jobs_in(store, &Scope::Trusted);
                assert!(
                    !stored.contains(&"report".to_string()),
                    "{report_if}: {stored:?}"
                );
                assert!(
                    !stored.contains(&"build".to_string()),
                    "{report_if}: {stored:?}"
                );
            }

            let again = run(&mut sim, &push(&sha));
            assert_eq!(gate(&again), Outcome::Success, "{report_if}: {again}");
            assert!(ran(&again).contains(&"report"), "{report_if}: {again}");
            assert!(ran(&again).contains(&"build"), "{report_if}: {again}");
        }
    }
}

#[test]
fn a_failure_downloader_from_a_planned_job_warns() {
    let stderr = generate_stderr(&config("", "failure()", INPUTS));
    assert!(stderr.contains(ARTIFACT_CODE), "{stderr}");
    assert!(
        stderr.contains("job `report` downloads artifacts")
            && stderr.contains("failure()")
            && stderr.contains("`build`"),
        "{stderr}"
    );
    // Planned, `!cancelled()` and `always()` downloaders don't warn.
    for report_if in ["'!cancelled()'", "always()"] {
        let stderr = generate_stderr(&config("", report_if, INPUTS));
        assert!(!stderr.contains(ARTIFACT_CODE), "{report_if}: {stderr}");
    }
}

/// Without `inputs` the planner can't plan the report, so it runs on every commit, and so do
/// the jobs it downloads from: correct, but nothing upstream ever skips. cigen says so.
#[test]
fn a_downloader_the_planner_cant_plan_runs_its_needs_and_warns() {
    let config = config("", "'!cancelled()'", "");
    let stderr = generate_stderr(&config);
    assert!(stderr.contains(ARTIFACT_CODE), "{stderr}");
    assert!(stderr.contains("inputs"), "{stderr}");

    let repo = repo_with(&config);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert_eq!(gate(&run(&mut sim, &push(&sha))), Outcome::Success);
    let again = run(&mut sim, &push(&sha));
    assert_eq!(gate(&again), Outcome::Success, "{again}");
    assert_eq!(ran(&again), JOBS, "{again}");
}

/// A need skipped by its own `if` produced nothing: only a pass counts, so a report that
/// succeeds without it records nothing. (A running report runs every need the plan plans, so a
/// plan skip never stands in for a pass here.)
#[test]
fn a_need_skipped_by_its_own_if_blocks_the_downloaders_record() {
    let config = config("", "'!cancelled()'", INPUTS)
        .replace(
            "        inputs: ['capture/**']\n",
            "        inputs: ['capture/**']\n        github:\n          if: github.event_name == 'pull_request'\n",
        )
        .replace(
            "          - uses: actions/download-artifact@v4\n            with: { name: shots, path: got/shots }\n",
            "",
        );
    let store = PassStore::start().expect("start the pass store");
    store.set_default_branch(42, "main");
    let top = format!("pass_store:\n  url: {}\n", store.url());
    let stored = config.replacen("provider: github\n", &format!("provider: github\n{top}"), 1);
    for (config, store) in [(config.clone(), None), (stored, Some(&store))] {
        let repo = repo_with(&config);
        repo.write("report/report.sh", "cat got/bin/bin\n");
        let mut sim = simulator(&repo);
        if let Some(store) = store {
            sim.repository_ids(42, 7);
            sim.oidc_provider(store.oidc());
        }
        let sha = repo.commit("initial");
        let first = run(&mut sim, &push(&sha));
        assert_eq!(first.job("capture").result, Outcome::Skipped, "{first}");
        assert_eq!(first.job("report").result, Outcome::Success, "{first}");
        if let Some(store) = store {
            assert_eq!(jobs_in(store, &Scope::Trusted), ["build"]);
        }
        let again = run(&mut sim, &push(&sha));
        assert_eq!(again.job("report").result, Outcome::Success, "{again}");
        assert!(ran(&again).contains(&"report"), "{again}");
    }
}
