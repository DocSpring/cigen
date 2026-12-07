//! Issue #240's edges, from the review of #267. A planned downloader records a pass only when
//! every job it waits for passed in that run, except a job that runs only when something failed
//! or was cancelled, which skipping on a green run doesn't break. A downloader that runs only on
//! `cancelled()` can't pass on a green run, so the planner leaves it out, as before.

use crate::support;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

const ARTIFACT_CODE: &str = "GITHUB_ARTIFACT_FROM_SKIPPING_JOB";

fn schedule(sha: &str) -> Event {
    Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// `build` uploads `bin` (with `build_extra` in its config); `report` needs `report_needs`,
/// runs under `report_if` and downloads `bin` with `continue-on-error`, as cigen's warning
/// advises. `extra_jobs` adds jobs.
fn config(build_extra: &str, report_if: &str, report_needs: &str, extra_jobs: &str) -> String {
    format!(
        "provider: github\ngithub:\n  on:\n    push: {{ branches: [main] }}\n    schedule:\n      - cron: '0 3 * * *'\n\
         workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         build:\n        image: rust:latest\n        inputs: ['src/**']\n{build_extra}        steps:\n          \
         - run: {{ name: Build, command: 'mkdir -p out && cp src/build.sh out/bin' }}\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: out }}\n      \
         report:\n        image: rust:latest\n        needs: [{report_needs}]\n        inputs: ['report/**']\n        \
         github:\n          if: {report_if}\n        steps:\n          \
         - uses: actions/download-artifact@v4\n            continue-on-error: true\n            with: {{ name: bin, path: got/bin }}\n          \
         - run: {{ name: Report, command: sh report/report.sh }}\n{extra_jobs}"
    )
}

fn repo_with(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/build.sh", "echo building\n")
        .write("report/report.sh", "ls got/bin || true\n")
        .write("notify/notify.sh", "echo notify\n")
        .generate();
    repo
}

fn run(sim: &mut Simulator, event: &Event) -> RunReport {
    let report = sim.run(WORKFLOW, event).expect("run the workflow");
    assert!(report.triggered, "{report}");
    report
}

/// Whether `job` did its work: it ran, and ran its own step rather than skipping on a pass.
fn worked(run: &RunReport, job: &str) -> bool {
    run.job(job).result != Outcome::Skipped
        && run
            .job(job)
            .ran(if job == "report" { "Report" } else { "Build" })
}

/// A scheduled run skips `build` by its own `if`, so `report` runs on nothing. It records
/// nothing, so the next push, which runs `build`, runs `report` too.
#[test]
fn a_producer_skipped_by_its_own_if_blocks_the_record() {
    let repo = repo_with(&config(
        "        github:\n          if: github.event_name != 'schedule'\n",
        "'!cancelled()'",
        "build",
        "",
    ));
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let scheduled = run(&mut sim, &schedule(&sha));
    assert_eq!(
        scheduled.job("build").result,
        Outcome::Skipped,
        "{scheduled}"
    );
    assert!(worked(&scheduled, "report"), "{scheduled}");
    let pushed = run(&mut sim, &push(&sha));
    assert!(worked(&pushed, "build"), "{pushed}");
    assert!(worked(&pushed, "report"), "{pushed}");
}

/// A `failure()` job among the report's needs skips on every green run; that doesn't keep
/// the report from recording, so an unchanged push skips everything.
#[test]
fn a_failure_job_skipped_on_a_green_run_doesnt_block_the_record() {
    let notify = "      notify:\n        image: rust:latest\n        needs: [build]\n        \
                  inputs: ['notify/**']\n        github:\n          if: failure()\n        steps:\n          \
                  - run: { name: Notify, command: sh notify/notify.sh }\n";
    let repo = repo_with(&config("", "'!cancelled()'", "build, notify", notify));
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    assert_eq!(first.job("notify").result, Outcome::Skipped, "{first}");
    assert!(worked(&first, "report"), "{first}");
    let again = run(&mut sim, &push(&sha));
    assert_eq!(again.job("cigen_gate").result, Outcome::Success, "{again}");
    assert!(!worked(&again, "build"), "{again}");
    assert!(!worked(&again, "report"), "{again}");
}

/// `if: cancelled()` never runs on a green run, so it would never record, and planned, it
/// would run `build` on every push. The planner leaves it out with its `if` untouched, and
/// warns that the plan may skip what it downloads from.
#[test]
fn a_cancelled_only_downloader_stays_out_of_the_plan() {
    let config = config("", "cancelled()", "build", "");
    let repo = repo_with(&config);
    let generated = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&generated).unwrap();
    assert_eq!(
        workflow["jobs"]["report"]["if"].as_str(),
        Some("cancelled()")
    );
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    run(&mut sim, &push(&sha));
    let again = run(&mut sim, &push(&sha));
    assert!(!worked(&again, "build"), "{again}");

    let output = support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(ARTIFACT_CODE) && stderr.contains("`build`"),
        "{stderr}"
    );
}
