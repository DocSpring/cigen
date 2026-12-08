//! Issue #285: `cigen replay` records a downloader's pass as the GitHub provider generates it
//! (`src/replay/records.rs`). A downloader whose download may pass on nothing records only when
//! each producer it waits for that checks its own pass in the job ran its steps, and never
//! behind one it can't read (a GitHub matrix). Before, replay took every run as recording, so
//! it counted skips CI never makes.

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01
const IMAGE: &str =
    "image: 'rust:latest@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'";
const LENIENT: &str = "            continue-on-error: true\n";

/// `build` (inputs `src/**`, `build_extra` after them) uploads `bin`; `report` (inputs
/// `tests/**`) needs it and downloads `bin`, with `download_extra` on the download step.
fn config(workflow: &str, build_extra: &str, download_extra: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n{workflow}    jobs:\n      \
         build:\n        {IMAGE}\n        inputs: ['src/**']\n{build_extra}        steps:\n          \
         - run: make build\n          \
         - uses: actions/upload-artifact@v4\n            with: {{ name: bin, path: out }}\n      \
         report:\n        {IMAGE}\n        inputs: ['tests/**']\n        needs: [build]\n        steps:\n          \
         - uses: actions/download-artifact@v4\n            with: {{ name: bin, path: got }}\n{download_extra}          \
         - run: make report\n"
    )
}

/// c1 adds everything, c2 changes `tests/` (only `report`'s input), c3 and c4 the README.
fn replay(config: &str) -> serde_json::Value {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "v1")
        .write("tests/a.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("tests/a.rs", "v2");
    repo.commit_at("c2: tests", START + DAY);
    repo.write("README.md", "v2");
    repo.commit_at("c3: readme", START + 2 * DAY);
    repo.write("README.md", "v3");
    repo.commit_at("c4: readme", START + 3 * DAY);
    // Action tags (`@v4`) count as fixed, as image tags do.
    report(repo.path(), &["--last", "4", "--assume-fixed-images"], &[])
}

const PLANNER: &str = "    skip: planner\n";
const IN_JOB: &str = "        skip: in_job\n";

#[test]
fn a_downloader_whose_producer_skipped_records_nothing() {
    // At c2 `build` finds its pass and uploads nothing, so `report` records nothing, and runs
    // again at c3 and c4.
    for (workflow, build_extra) in [("", ""), (PLANNER, IN_JOB)] {
        let report = replay(&config(workflow, build_extra, LENIENT));
        assert_eq!(counts(&report, "build"), (1, 3), "{report:#}");
        assert_eq!(counts(&report, "report"), (4, 0), "{workflow}{report:#}");
    }
}

#[test]
fn a_plain_download_records_as_before() {
    // It fails when `bin` is missing, so it passing proves `build` ran: it records at c2.
    let report = replay(&config("", "", ""));
    assert_eq!(counts(&report, "report"), (2, 2), "{report:#}");
}

#[test]
fn a_downloader_behind_a_github_matrix_producer_never_records() {
    let matrix =
        "        github:\n          strategy:\n            matrix:\n              os: [a]\n";
    let report = replay(&config("", matrix, LENIENT));
    assert_eq!(counts(&report, "report"), (4, 0), "{report:#}");
    let report = replay(&config("", matrix, ""));
    assert_eq!(counts(&report, "report"), (2, 2), "{report:#}");
}
