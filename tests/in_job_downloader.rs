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

/// When its producer ran its steps and uploaded, the downloader records (#280), and a change to
/// the producer's input runs both again.
#[test]
fn a_downloader_whose_producer_ran_records_and_reruns_with_it() {
    for (workflow_skip, job_skip) in CASES {
        let repo = repo_with(&config(workflow_skip, job_skip));
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let first = run(&mut sim, &push(&sha));
        assert!(
            first.job("report").step("Report").log.contains("building"),
            "{first}"
        );
        let again = run(&mut sim, &push(&sha));
        assert!(!again.job("report").ran("Report"), "{workflow_skip}{again}");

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
            "{workflow_skip}{changed}"
        );
    }
}

/// A plain download (no `continue-on-error`) behind a producer that checks its own pass: an
/// unchanged push skips both, and so does an unrelated commit. Before #280 the downloader never
/// recorded, so it ran again while its producer skipped, and its download failed.
#[test]
fn a_plain_download_skips_with_its_producer() {
    for (workflow_skip, job_skip) in CASES {
        let repo = repo_with(&config(workflow_skip, job_skip).replace(PLAIN_FROM, PLAIN_TO));
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        run(&mut sim, &push(&sha));
        let again = run(&mut sim, &push(&sha));
        assert!(!again.job("report").ran("Report"), "{workflow_skip}{again}");
        repo.write("README.md", "unrelated\n");
        let sha = repo.commit("unrelated");
        let unrelated = run(&mut sim, &push(&sha));
        assert!(
            !unrelated.job("report").ran("Report"),
            "{workflow_skip}{unrelated}"
        );
    }
}

/// An empty name downloads every artifact and passes when there are none, so a downloader
/// behind a producer that skipped its steps must not record (`name: ''`, `name:` and a blank).
#[test]
fn an_empty_name_records_only_when_its_producer_ran() {
    for empty in ["''", "", "' '"] {
        let to = format!("            with: {{ name: {empty}, path: got }}\n");
        // A download with no name is a write cigen can't list (#579): trusted, the job skips.
        let repo = repo_with(&trusted(&config("", "").replace(PLAIN_FROM, &to)));
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        run(&mut sim, &push(&sha));
        // Only `report`'s input changes: `build` skips its steps and uploads nothing, and the
        // download passes on nothing.
        repo.write(
            "report/report.sh",
            "cat got/bin/bin || echo no artifact, again\n",
        );
        let sha = repo.commit("change the report");
        let changed = run(&mut sim, &push(&sha));
        assert!(!changed.job("build").ran("Build"), "{changed}");
        assert!(changed.job("report").ran("Report"), "{changed}");
        // It ran on nothing, so it recorded nothing: the same commit runs it again.
        let again = run(&mut sim, &push(&sha));
        assert!(again.job("report").ran("Report"), "{empty:?}: {again}");
    }
}

const PLAIN_FROM: &str =
    "            with: { name: bin, path: got }\n            continue-on-error: true\n";
const PLAIN_TO: &str = "            with: { name: bin, path: got }\n";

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

/// `config` with `report`'s Report step trusted (`trust_inputs`): after a download of an artifact
/// no needed job uploads by that name, a write cigen can't list (#579), the job skips only so.
fn trusted(config: &str) -> String {
    config.replace(
        "command: sh report/report.sh }",
        "command: sh report/report.sh }\n            trust_inputs: reads the artifact only",
    )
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
        .find(|step| step["uses"].as_str() == Some("./.github/cigen/skip-end"))
        .unwrap_or_else(|| panic!("no record step: {steps:?}"));
    record["if"].as_str().unwrap().to_string()
}

const RAN: &str = "needs.build.outputs.cigen_ran == 'true'";

#[test]
fn a_producer_that_checks_its_own_pass_must_have_run_its_steps() {
    // `build` says whether it ran its steps, and `report` records only when it did.
    let record = record_if(&config("", ""));
    assert!(record.ends_with(&format!(" && {RAN}")), "{record}");
    // A producer the planner runs whenever it runs: when the plan skips it, `report` is skipped
    // too, so it never runs on nothing.
    let planned = config("    skip: planner\n", "").replacen(
        "        needs: [build]\n",
        "        skip: in_job\n        needs: [build]\n",
        1,
    );
    assert!(!record_if(&planned).contains("cigen_ran"));
    // A need that runs only when something failed skips on every green run, the only kind that
    // records.
    let failure_only = config("", "").replace(
        "        image: rust:latest\n        inputs: ['src/**']\n",
        "        image: rust:latest\n        inputs: ['src/**']\n        github:\n          if: failure()\n",
    );
    assert!(!record_if(&failure_only).contains("cigen_ran"));
    // The job that builds cigen has no skip flow: it runs every time, so it always uploads.
    let install = config("", "").replacen(
        "provider: github\n",
        "provider: github\ncigen_install:\n  job: build\n",
        1,
    );
    assert!(!record_if(&install).contains("cigen_ran"));
    // A need that uploads nothing doesn't matter to a download. Its download is a write cigen
    // can't list (#579).
    let no_upload = config("", "")
        .replace(
            "          - uses: actions/upload-artifact@v4\n            with: { name: bin, path: out }\n",
            "",
        )
;
    let no_upload = trusted(&no_upload);
    assert!(!record_if(&no_upload).contains("cigen_ran"));
    let repo = repo_with(&no_upload);
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(!workflow.contains("cigen_ran:"), "{workflow}");
    // An upload inside a command counts: cigen expands the command where it's used.
    let command = config("", "")
        .replace(
            "          - uses: actions/upload-artifact@v4\n            with: { name: bin, path: out }\n",
            "          - upload_bin\n",
        )
        .replacen(
            "workflows:\n",
            "commands:\n  upload_bin:\n    steps:\n      - uses: actions/upload-artifact@v4\n        with: { name: bin, path: out }\nworkflows:\n",
            1,
        );
    assert!(record_if(&command).contains("cigen_ran"));
    // So does any action but a few that never upload: a composite or third-party one may. Its
    // artifact's name is unknown, so the download is a write cigen can't list (#579).
    let action = trusted(&config("", "").replace(
        "          - uses: actions/upload-artifact@v4\n            with: { name: bin, path: out }\n",
        "          - uses: some-org/upload-bin@v1\n",
    ));
    assert!(record_if(&action).contains("cigen_ran"));
    // A plain download fails when the artifact is missing, so it needs no `cigen_ran`.
    let plain = config("", "").replace(PLAIN_FROM, PLAIN_TO);
    assert!(!record_if(&plain).contains("cigen_ran"));
    let repo = repo_with(&plain);
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    assert!(!workflow.contains("cigen_ran:"), "{workflow}");
}

#[test]
fn a_producer_it_cant_read_stops_the_record() {
    // Behind another job: `needs` names only the direct needs, so `report` can't see `build`.
    let middle = config("", "")
        .replace("        needs: [build]\n", "        needs: [middle]\n")
        .replace(
            "      report:\n",
            "      middle:\n        image: rust:latest\n        needs: [build]\n        inputs: ['lib/**']\n        steps:\n          - run: echo middle\n      report:\n",
        );
    assert_eq!(record_if(&middle), "false");
    // A GitHub matrix: its instances share one set of outputs.
    let matrix = config("", "").replacen(
        "        inputs: ['src/**']\n",
        "        inputs: ['src/**']\n        github:\n          strategy:\n            matrix:\n              rust: [stable, beta]\n",
        1,
    );
    assert_eq!(record_if(&matrix), "false");
}
