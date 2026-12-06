//! Whether this machine's temp directory folds case (macOS's default filesystem, ext4's casefold).
//! The planner refuses to plan a skip in a workspace that folds case, where it could see fewer
//! files than a job (`src/commands/plan_github/linux_only.rs`), so a test that asserts a planned
//! skip can't pass there. It returns early instead: run those tests on Linux, or with
//! `scripts/on-dev`.

use std::sync::OnceLock;

/// Whether the temp directory, where every fixture repo lives, folds case: a file written there is
/// found under its name in other case.
pub fn folds_case() -> bool {
    static FOLDS: OnceLock<bool> = OnceLock::new();
    *FOLDS.get_or_init(|| {
        let dir = tempfile::tempdir().expect("create temp dir");
        std::fs::write(dir.path().join("Case-Probe"), "").expect("write the probe");
        dir.path().join("CASE-PROBE").exists()
    })
}

/// For a test that asserts the planner skips a job: `true`, after saying so, where it can't, so
/// the test returns early.
pub fn planned_skips_refused() -> bool {
    let folds = folds_case();
    if folds {
        eprintln!(
            "skipped: case-insensitive filesystem; the planner refuses to skip here by design"
        );
    }
    folds
}
